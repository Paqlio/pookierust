use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const BUCKETS: usize = 64;

pub struct Histogram {
    buckets: [AtomicU64; BUCKETS],
    count: AtomicU64,
    sum_us: AtomicU64,
    max_us: AtomicU64,
}

impl Histogram {
    pub const fn new() -> Self {
        Self {
            buckets: [const { AtomicU64::new(0) }; BUCKETS],
            count: AtomicU64::new(0),
            sum_us: AtomicU64::new(0),
            max_us: AtomicU64::new(0),
        }
    }

    pub fn record(&self, duration: Duration) {
        let micros = duration.as_micros().min(u64::MAX as u128) as u64;
        let bucket = if micros <= 1 {
            0
        } else {
            (64 - micros.leading_zeros()) as usize
        }
        .min(BUCKETS - 1);
        self.buckets[bucket].fetch_add(1, Ordering::Relaxed);
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_us.fetch_add(micros, Ordering::Relaxed);
        self.max_us.fetch_max(micros, Ordering::Relaxed);
    }

    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Value {
        let count = self.count.load(Ordering::Relaxed);
        if count == 0 {
            return json!({
                "count": 0,
                "avgMs": 0.0,
                "maxMs": 0.0,
                "p50Ms": 0.0,
                "p95Ms": 0.0,
                "p99Ms": 0.0,
            });
        }
        let mut cumulative = 0u64;
        let mut p50 = 0u64;
        let mut p95 = 0u64;
        let mut p99 = 0u64;
        let target50 = (count as f64 * 0.50).ceil() as u64;
        let target95 = (count as f64 * 0.95).ceil() as u64;
        let target99 = (count as f64 * 0.99).ceil() as u64;
        for (index, bucket) in self.buckets.iter().enumerate() {
            cumulative += bucket.load(Ordering::Relaxed);
            if cumulative == 0 {
                continue;
            }
            let upper = if index == 0 {
                1
            } else {
                1u64.checked_shl(index as u32).unwrap_or(u64::MAX)
            };
            if p50 == 0 && cumulative >= target50 {
                p50 = upper;
            }
            if p95 == 0 && cumulative >= target95 {
                p95 = upper;
            }
            if p99 == 0 && cumulative >= target99 {
                p99 = upper;
                break;
            }
        }
        let avg_us = self.sum_us.load(Ordering::Relaxed) as f64 / count as f64;
        let max_us = self.max_us.load(Ordering::Relaxed);
        let to_ms = |us: f64| ((us / 100.0).round()) / 10.0;
        json!({
            "count": count,
            "avgMs": to_ms(avg_us),
            "maxMs": to_ms(max_us as f64),
            "p50Ms": to_ms(p50 as f64),
            "p95Ms": to_ms(p95 as f64),
            "p99Ms": to_ms(p99 as f64),
        })
    }
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Metrics {
    pub commands: Histogram,
    pub events: Histogram,
    pub interaction_response: Histogram,
    pub autocomplete: Histogram,
    pub render_queue: Histogram,
    pub render: Histogram,
    pub disk_save: Histogram,
    pub external_http: Histogram,
    pub gateway_ping_us: AtomicU64,
    pub commands_total: AtomicU64,
    pub events_total: AtomicU64,
    pub interactions_duplicate: AtomicU64,
    pub interactions_rejected: AtomicU64,
    pub interaction_response_errors: AtomicU64,
    pub interaction_40060: AtomicU64,
    pub command_errors: AtomicU64,
    pub event_errors: AtomicU64,
    pub render_total: AtomicU64,
    pub render_rejected: AtomicU64,
    pub render_active: AtomicU64,
    pub render_pending: AtomicU64,
    pub render_pending_max: AtomicU64,
    pub disk_errors: AtomicU64,
    pub log_dropped: AtomicU64,
    pub workflow_dropped: AtomicU64,
    pub last_save_ms: AtomicU64,
    pub last_save_at: AtomicU64,
}

impl Metrics {
    const fn new() -> Self {
        Self {
            commands: Histogram::new(),
            events: Histogram::new(),
            interaction_response: Histogram::new(),
            autocomplete: Histogram::new(),
            render_queue: Histogram::new(),
            render: Histogram::new(),
            disk_save: Histogram::new(),
            external_http: Histogram::new(),
            gateway_ping_us: AtomicU64::new(0),
            commands_total: AtomicU64::new(0),
            events_total: AtomicU64::new(0),
            interactions_duplicate: AtomicU64::new(0),
            interactions_rejected: AtomicU64::new(0),
            interaction_response_errors: AtomicU64::new(0),
            interaction_40060: AtomicU64::new(0),
            command_errors: AtomicU64::new(0),
            event_errors: AtomicU64::new(0),
            render_total: AtomicU64::new(0),
            render_rejected: AtomicU64::new(0),
            render_active: AtomicU64::new(0),
            render_pending: AtomicU64::new(0),
            render_pending_max: AtomicU64::new(0),
            disk_errors: AtomicU64::new(0),
            log_dropped: AtomicU64::new(0),
            workflow_dropped: AtomicU64::new(0),
            last_save_ms: AtomicU64::new(0),
            last_save_at: AtomicU64::new(0),
        }
    }
}

pub fn metrics() -> &'static Metrics {
    static METRICS: OnceLock<Metrics> = OnceLock::new();
    METRICS.get_or_init(Metrics::new)
}

pub fn uptime_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn runtime_snapshot() -> Value {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return json!({});
    };
    let metrics = handle.metrics();
    let workers = metrics.num_workers();
    let mut busy = Duration::ZERO;
    for worker in 0..workers {
        busy = busy.saturating_add(metrics.worker_total_busy_duration(worker));
    }
    json!({
        "workers": workers,
        "aliveTasks": metrics.num_alive_tasks(),
        "queueDepth": metrics.global_queue_depth(),
        "workersBusyMs": busy.as_millis() as u64,
    })
}

pub fn process_snapshot() -> Value {
    let process = crate::utils::sysinfo::stats();
    json!({
        "uptimeMs": uptime_ms(),
        "memoryUsed": process.memory_used,
        "memoryMax": process.memory_total,
        "memoryPercent": if process.memory_total > 0 {
            (process.memory_used as f64 * 1000.0 / process.memory_total as f64).round() / 10.0
        } else { 0.0 },
        "cpuPercent": (process.cpu_percent * 10.0).round() / 10.0,
        "threads": process.threads,
    })
}

pub fn gateway_ping_ms() -> i64 {
    let micros = metrics().gateway_ping_us.load(Ordering::Relaxed);
    if micros == 0 {
        -1
    } else {
        (micros / 1000) as i64
    }
}

pub fn render_active() -> u64 {
    metrics().render_active.load(Ordering::Relaxed)
}

pub fn render_pending() -> u64 {
    metrics().render_pending.load(Ordering::Relaxed)
}

pub fn last_save_ms() -> i64 {
    metrics().last_save_ms.load(Ordering::Relaxed) as i64
}

pub fn snapshot() -> Value {
    let m = metrics();
    json!({
        "gatewayPingMs": gateway_ping_ms(),
        "commandsTotal": m.commands_total.load(Ordering::Relaxed),
        "eventsTotal": m.events_total.load(Ordering::Relaxed),
        "duplicateInteractions": m.interactions_duplicate.load(Ordering::Relaxed),
        "rejectedInteractions": m.interactions_rejected.load(Ordering::Relaxed),
        "interactionResponseErrors": m.interaction_response_errors.load(Ordering::Relaxed),
        "interaction40060": m.interaction_40060.load(Ordering::Relaxed),
        "commandErrors": m.command_errors.load(Ordering::Relaxed),
        "eventErrors": m.event_errors.load(Ordering::Relaxed),
        "renderTotal": m.render_total.load(Ordering::Relaxed),
        "renderRejected": m.render_rejected.load(Ordering::Relaxed),
        "diskErrors": m.disk_errors.load(Ordering::Relaxed),
        "logDropped": m.log_dropped.load(Ordering::Relaxed),
        "workflowDropped": m.workflow_dropped.load(Ordering::Relaxed),
        "renderActive": m.render_active.load(Ordering::Relaxed),
        "renderPending": m.render_pending.load(Ordering::Relaxed),
        "renderPendingMax": m.render_pending_max.load(Ordering::Relaxed),
        "lastSaveMs": m.last_save_ms.load(Ordering::Relaxed),
        "lastSaveAt": m.last_save_at.load(Ordering::Relaxed),
        "process": process_snapshot(),
        "runtime": runtime_snapshot(),
        "latency": {
            "commands": m.commands.snapshot(),
            "events": m.events.snapshot(),
            "interactionResponse": m.interaction_response.snapshot(),
            "autocomplete": m.autocomplete.snapshot(),
            "renderQueue": m.render_queue.snapshot(),
            "render": m.render.snapshot(),
            "diskSave": m.disk_save.snapshot(),
            "externalHttp": m.external_http.snapshot(),
        }
    })
}
