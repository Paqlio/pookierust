use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::sync::Semaphore;

const API_URL: &str = "https://graphql.anilist.co";
const STALE: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_CACHE: usize = 256;

struct CacheEntry {
    data: Value,
    expires_at: Instant,
}

fn inflight() -> &'static Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>> {
    static INFLIGHT: OnceLock<Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = inflight().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = map.get(key).and_then(Weak::upgrade) {
        return existing;
    }
    if map.len() > MAX_CACHE * 2 {
        map.retain(|_, weak| weak.strong_count() > 0);
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    map.insert(key.to_string(), Arc::downgrade(&lock));
    lock
}

fn cached_entry(key: &str) -> Option<CacheEntry> {
    cache().lock().ok().and_then(|map| {
        map.get(key).map(|entry| CacheEntry {
            data: entry.data.clone(),
            expires_at: entry.expires_at,
        })
    })
}

fn is_fresh(entry: Option<&CacheEntry>) -> bool {
    entry.is_some_and(|entry| entry.expires_at > Instant::now())
}

struct Metrics {
    hits: u64,
    misses: u64,
    requests: u64,
    evictions: u64,
    last_status: i64,
    last_error: String,
    last_success: u64,
    last_latency_ms: u64,
    rate_limited_until: Option<Instant>,
}

fn cache() -> &'static Mutex<HashMap<String, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn metrics() -> &'static Mutex<Metrics> {
    static METRICS: OnceLock<Mutex<Metrics>> = OnceLock::new();
    METRICS.get_or_init(|| {
        Mutex::new(Metrics {
            hits: 0,
            misses: 0,
            requests: 0,
            evictions: 0,
            last_status: 0,
            last_error: String::new(),
            last_success: 0,
            last_latency_ms: 0,
            rate_limited_until: None,
        })
    })
}

fn permits() -> &'static Semaphore {
    static PERMITS: OnceLock<Semaphore> = OnceLock::new();
    PERMITS.get_or_init(|| Semaphore::new(4))
}

fn cache_key(query: &str, variables: &Value) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(query.as_bytes());
    hasher.update(b"|");
    hasher.update(variables.to_string().as_bytes());
    hex::encode(&hasher.finalize()[..8])
}

pub async fn query(query: &str, variables: Value, ttl_seconds: u64) -> Option<Value> {
    let key = cache_key(query, &variables);
    let cached = cached_entry(&key);
    if is_fresh(cached.as_ref()) {
        if let Ok(mut m) = metrics().lock() {
            m.hits += 1;
        }
        return cached.map(|entry| entry.data);
    }
    let lock = key_lock(&key);
    let _guard = lock.lock().await;
    let cached = cached_entry(&key);
    if is_fresh(cached.as_ref()) {
        if let Ok(mut m) = metrics().lock() {
            m.hits += 1;
        }
        return cached.map(|entry| entry.data);
    }
    let now = Instant::now();
    if let Ok(guard) = metrics().lock()
        && guard.rate_limited_until.is_some_and(|until| until > now)
    {
        return stale(cached.as_ref());
    }
    if let Ok(mut m) = metrics().lock() {
        m.misses += 1;
    }
    let Ok(_permit) = permits().acquire().await else {
        return stale(cached.as_ref());
    };
    let started = Instant::now();
    match fetch(query, variables).await {
        Ok(data) => {
            if let Ok(mut map) = cache().lock() {
                map.insert(
                    key,
                    CacheEntry {
                        data: data.clone(),
                        expires_at: Instant::now() + Duration::from_secs(ttl_seconds.max(15)),
                    },
                );
                if map.len() > MAX_CACHE {
                    let mut entries: Vec<(String, Instant)> =
                        map.iter().map(|(k, v)| (k.clone(), v.expires_at)).collect();
                    entries.sort_by_key(|(_, expires)| *expires);
                    let excess = map.len() - MAX_CACHE + 32;
                    for (key, _) in entries.into_iter().take(excess) {
                        if map.remove(&key).is_some()
                            && let Ok(mut m) = metrics().lock()
                        {
                            m.evictions += 1;
                        }
                    }
                }
            }
            if let Ok(mut m) = metrics().lock() {
                m.last_success = epoch_seconds();
                m.last_error.clear();
                m.last_latency_ms = started.elapsed().as_millis() as u64;
                m.rate_limited_until = None;
            }
            Some(data)
        }
        Err(error) => {
            if let Ok(mut m) = metrics().lock() {
                m.last_error = error;
                m.last_latency_ms = started.elapsed().as_millis() as u64;
            }
            stale(cached.as_ref())
        }
    }
}

async fn fetch(query: &str, variables: Value) -> Result<Value, String> {
    let payload = json!({ "query": query, "variables": variables }).to_string();
    let mut last_error = String::from("AniList request failed");
    for attempt in 0..3 {
        if let Ok(mut m) = metrics().lock() {
            m.requests += 1;
        }
        let response = crate::utils::http::client()
            .post(API_URL)
            .timeout(Duration::from_secs(12))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .header("User-Agent", "Pookie-chan/1.0")
            .body(payload.clone())
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(err) => {
                last_error = err.to_string();
                if attempt < 2 {
                    let delay = 300u64.saturating_mul(1u64 << attempt) + rand::random_range(0..200);
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                continue;
            }
        };
        let status = response.status();
        if let Ok(mut m) = metrics().lock() {
            m.last_status = status.as_u16() as i64;
        }
        if status.as_u16() == 429 {
            let retry = response
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(1)
                .clamp(1, 5);
            if let Ok(mut m) = metrics().lock() {
                m.rate_limited_until = Some(Instant::now() + Duration::from_secs(retry));
                m.last_error = "AniList: rate limit aktywny".into();
            }
            return Err("AniList HTTP 429".into());
        }
        if status.is_server_error() {
            last_error = format!("AniList HTTP {status}");
            if attempt < 2 {
                let delay = 300u64.saturating_mul(1u64 << attempt) + rand::random_range(0..200);
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            continue;
        }
        if status != reqwest::StatusCode::OK {
            return Err(format!("AniList HTTP {status}"));
        }
        let body = response.text().await.map_err(|e| e.to_string())?;
        if body.len() > 4_000_000 {
            return Err("AniList: odpowiedź przekraca limit.".into());
        }
        let root: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        if root.get("errors").is_some_and(|v| !v.is_null()) {
            let message = root
                .get("errors")
                .cloned()
                .unwrap_or(Value::Null)
                .to_string();
            return Err(format!("AniList GraphQL: {message}"));
        }
        let data = root.get("data").cloned().filter(Value::is_object);
        return data.ok_or_else(|| "Brak obiektu data w odpowiedzi AniList.".to_string());
    }
    Err(last_error)
}

fn stale(cached: Option<&CacheEntry>) -> Option<Value> {
    let entry = cached?;
    if entry.expires_at.elapsed() < STALE || entry.expires_at > Instant::now() {
        Some(entry.data.clone())
    } else {
        None
    }
}

fn epoch_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn clear() {
    if let Ok(mut map) = cache().lock() {
        map.clear();
    }
}

pub fn status() -> Value {
    let cache_size = cache().lock().map(|map| map.len()).unwrap_or(0);
    let (hits, misses, requests, evictions, last_status, last_error, last_success, last_latency_ms) =
        metrics()
            .lock()
            .map(|m| {
                (
                    m.hits,
                    m.misses,
                    m.requests,
                    m.evictions,
                    m.last_status,
                    m.last_error.clone(),
                    m.last_success,
                    m.last_latency_ms,
                )
            })
            .unwrap_or_default();
    let total = hits.saturating_add(misses);
    let hit_rate = if total > 0 {
        ((hits as f64 * 1000.0 / total as f64).round()) / 10.0
    } else {
        0.0
    };
    json!({
        "cacheSize": cache_size,
        "maxCache": MAX_CACHE,
        "hits": hits,
        "misses": misses,
        "hitRate": hit_rate,
        "requests": requests,
        "evictions": evictions,
        "inflight": inflight().lock().map(|map| map.values().filter(|weak| weak.strong_count() > 0).count()).unwrap_or(0),
        "lastSuccess": last_success,
        "lastLatencyMs": last_latency_ms,
        "lastError": last_error,
        "lastStatus": last_status,
    })
}
