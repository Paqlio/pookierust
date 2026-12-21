use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;

const GOOGLE: &str =
    "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl=pl&q=";
const MYMEMORY: &str = "https://api.mymemory.translated.net/get?langpair=en%7Cpl&q=";
const MAX_INPUT: usize = 700;
const CACHE_SIZE: usize = 256;

fn cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub async fn to_polish(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let source: String = text.chars().take(MAX_INPUT).collect();
    if let Some(cached) = cache()
        .lock()
        .ok()
        .and_then(|map| map.get(&source).cloned())
    {
        return cached;
    }
    let encoded = urlencoding::encode(&source);
    let mut translated = from_google(&encoded).await;
    if translated.as_deref().is_none_or(|t| t.trim().is_empty()) {
        translated = from_mymemory(&encoded).await;
    }
    let result = translated
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| source.clone());
    if let Ok(mut map) = cache().lock() {
        if map.len() >= CACHE_SIZE
            && let Some(first) = map.keys().next().cloned()
        {
            map.remove(&first);
        }
        map.insert(source, result.clone());
    }
    result
}

async fn from_google(encoded: &str) -> Option<String> {
    let body = crate::utils::http::get_string(
        &format!("{GOOGLE}{encoded}"),
        Duration::from_secs(3),
        64 * 1024,
    )
    .await
    .ok()?;
    let root: Value = serde_json::from_str(&body).ok()?;
    let mut result = String::new();
    if let Some(array) = root.as_array() {
        for element in array {
            if let Some(segment) = element.as_array() {
                if let Some(first) = segment.first().and_then(Value::as_str) {
                    result.push_str(first);
                }
            } else if let Some(text) = element.as_str() {
                result.push_str(text);
            }
        }
    }
    (!result.is_empty()).then_some(result)
}

async fn from_mymemory(encoded: &str) -> Option<String> {
    let body = crate::utils::http::get_string(
        &format!("{MYMEMORY}{encoded}"),
        Duration::from_secs(3),
        64 * 1024,
    )
    .await
    .ok()?;
    let root: Value = serde_json::from_str(&body).ok()?;
    let translated = root.get("responseData")?.get("translatedText")?.as_str()?;
    if translated.starts_with("MYMEMORY WARNING") {
        None
    } else {
        Some(translated.to_string())
    }
}
