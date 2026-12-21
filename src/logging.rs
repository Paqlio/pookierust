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
