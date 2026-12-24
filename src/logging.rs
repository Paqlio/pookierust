use std::io::IsTerminal;
use std::sync::OnceLock;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::reload;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Registry};

type FilterHandle = reload::Handle<EnvFilter, Registry>;

static FILTER_HANDLE: OnceLock<FilterHandle> = OnceLock::new();

fn env_filter(fallback: &str) -> EnvFilter {
    let filter = std::env::var("POOKIE_LOG")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            let value = fallback.trim();
            if value.is_empty() {
                "info".to_string()
            } else {
                value.to_string()
            }
        });
    EnvFilter::try_new(&filter).unwrap_or_else(|_| EnvFilter::new("info"))
}

pub fn init() {
    let (filter, filter_handle) = reload::Layer::new(env_filter("info"));
    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_target(false)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .compact();
    if tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .with(RingBufferLayer)
        .try_init()
        .is_ok()
    {
        let _ = FILTER_HANDLE.set(filter_handle);
    }
}

pub fn set_level(level: &str) {
    if std::env::var("POOKIE_LOG")
        .ok()
        .is_some_and(|value| !value.trim().is_empty())
    {
        return;
    }
    let value = level.trim();
    let value = if value.is_empty() { "info" } else { value };
    let filter = EnvFilter::try_new(value).unwrap_or_else(|_| EnvFilter::new("info"));
    if let Some(handle) = FILTER_HANDLE.get() {
        let _ = handle.reload(filter);
    }
}

use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

const LOG_LIMIT: usize = 1200;

static LOG_BUFFER: OnceLock<Mutex<VecDeque<Value>>> = OnceLock::new();

fn log_buffer() -> &'static Mutex<VecDeque<Value>> {
    LOG_BUFFER.get_or_init(|| Mutex::new(VecDeque::with_capacity(LOG_LIMIT)))
}

fn sanitize(value: &str) -> String {
    let mut out = value.replace('\u{0000}', "");
    let lower = out.to_lowercase();
    for marker in [
        "token=",
        "password=",
        "secret=",
        "authorization:",
        "cookie:",
        "csrf",
    ] {
        if let Some(index) = lower.find(marker) {
            let start = index + marker.len();
            let rest = out[start..].trim_start();
            let end = rest
                .find(char::is_whitespace)
                .map(|offset| rest[..offset].len())
                .unwrap_or(rest.len());
            if end > 0 {
                let redact_start = out.len() - rest.len();
                out.replace_range(redact_start..redact_start + end, "[redacted]");
            }
        }
    }
    if out.chars().count() > 4000 {
        out = out.chars().take(4000).collect::<String>() + "…";
    }
    out
}

struct LogVisitor {
    message: String,
    fields: Map<String, Value>,
}

impl Visit for LogVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        let name = field.name();
        if name == "message" {
            self.message = value.to_string();
        } else if ![
            "token",
            "secret",
            "password",
            "authorization",
            "cookie",
            "csrf",
            "session",
        ]
        .iter()
        .any(|s| name.to_lowercase().contains(s))
        {
            self.fields.insert(name.to_string(), json!(sanitize(value)));
        }
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let text = format!("{value:?}");
        self.record_str(field, &text);
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields.insert(field.name().to_string(), json!(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields.insert(field.name().to_string(), json!(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.fields.insert(field.name().to_string(), json!(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.fields.insert(field.name().to_string(), json!(value));
    }
}

struct RingBufferLayer;

impl<S: Subscriber> Layer<S> for RingBufferLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let mut visitor = LogVisitor {
            message: String::new(),
            fields: Map::new(),
        };
        event.record(&mut visitor);
        let entry = json!({
            "timestamp": chrono::Utc::now().timestamp_millis(),
            "level": meta.level().as_str().to_string(),
            "module": meta.target().to_string(),
            "message": sanitize(&visitor.message),
            "fields": visitor.fields,
        });
        if let Ok(mut buffer) = log_buffer().lock() {
            if buffer.len() >= LOG_LIMIT {
                buffer.pop_front();
            }
            buffer.push_back(entry);
        }
    }
}

pub fn recent_logs(level: &str, module: &str, search: &str, limit: usize) -> Vec<Value> {
    let Ok(buffer) = log_buffer().lock() else {
        return Vec::new();
    };
    let level_rank = |value: &str| match value.to_uppercase().as_str() {
        "ERROR" => 4,
        "WARN" => 3,
        "INFO" => 2,
        "DEBUG" => 1,
        _ => 0,
    };
    let min_rank = if level.trim().is_empty() {
        0
    } else {
        level_rank(level)
    };
    let term = search.trim().to_lowercase();
    let module_term = module.trim().to_lowercase();
    buffer
        .iter()
        .rev()
        .filter(|entry| {
            let lvl = entry.get("level").and_then(Value::as_str).unwrap_or("");
            let module_name = entry.get("module").and_then(Value::as_str).unwrap_or("");
            let message = entry.get("message").and_then(Value::as_str).unwrap_or("");
            (min_rank == 0 || level_rank(lvl) >= min_rank)
                && (module_term.is_empty() || module_name.to_lowercase().contains(&module_term))
                && (term.is_empty()
                    || message.to_lowercase().contains(&term)
                    || module_name.to_lowercase().contains(&term))
        })
        .take(limit.clamp(1, 500))
        .cloned()
        .collect()
}

pub fn grouped_logs(level: &str, module: &str, search: &str, limit: usize) -> Vec<Value> {
    let logs = recent_logs(level, module, search, 500);
    let mut groups: HashMap<String, Value> = HashMap::new();
    for entry in logs {
        let module_name = entry
            .get("module")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let message = entry
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let key = format!("{module_name}|{message}");
        let timestamp = entry.get("timestamp").and_then(Value::as_i64).unwrap_or(0);
        let level_text = entry
            .get("level")
            .and_then(Value::as_str)
            .unwrap_or("INFO")
            .to_string();
        groups
            .entry(key)
            .and_modify(|group| {
                let count = group.get("count").and_then(Value::as_i64).unwrap_or(0) + 1;
                group["count"] = json!(count);
                let first = group
                    .get("first")
                    .and_then(Value::as_i64)
                    .unwrap_or(timestamp);
                group["first"] = json!(first.min(timestamp));
                group["last"] = json!(timestamp);
                if level_text == "ERROR" {
                    group["level"] = json!("ERROR");
                }
            })
            .or_insert_with(|| {
                json!({
                    "module": module_name,
                    "message": message,
                    "level": level_text,
                    "count": 1,
                    "first": timestamp,
                    "last": timestamp,
                    "sample": entry,
                })
            });
    }
    let mut list: Vec<Value> = groups.into_values().collect();
    list.sort_by_key(|item| {
        std::cmp::Reverse(item.get("last").and_then(Value::as_i64).unwrap_or(0))
    });
    list.truncate(limit.clamp(1, 200));
    list
}
