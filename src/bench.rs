use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::managers::commands::CommandManager;
use crate::managers::events::EventManager;
use crate::metrics::Histogram;
use crate::utils::runtime;

fn measure(name: &str, count: u64, elapsed: Duration, histogram: &Histogram) -> Value {
    let latency = histogram.snapshot();
    let seconds = elapsed.as_secs_f64().max(0.000_001);
    json!({
        "scenario": name,
        "operations": count,
        "elapsedMs": (elapsed.as_millis()),
        "opsPerSecond": ((count as f64 / seconds).round() as u64),
        "latency": latency,
    })
}

fn snapshot_msg(index: u64) -> crate::logs::snapshot::MessageSnapshot {
    crate::logs::snapshot::MessageSnapshot {
        message_id: index.to_string(),
        guild_id: "1".to_string(),
        channel_id: "2".to_string(),
        author_id: "3".to_string(),
        author_name: "Bench".to_string(),
        content: format!("benchmark message {index}"),
        created_at: index as i64,
        edited_at: index as i64,
        ..Default::default()
    }
}

pub async fn run(soak_seconds: u64) -> Value {
    let mut scenarios = Vec::new();

    // Config read: ArcSwap load_full.
    let config_iterations = 1_000_000u64;
    let config_hist = Histogram::new();
    let config_start = Instant::now();
    for _ in 0..config_iterations {
        let op = Instant::now();
        let settings = crate::config_shared();
        std::hint::black_box(settings.log_level.len());
        config_hist.record(op.elapsed());
    }
    scenarios.push(measure(
        "config_read_arcswap",
        config_iterations,
        config_start.elapsed(),
        &config_hist,
    ));

    // Command lookup.
    let commands = CommandManager::new();
    let names = commands.names();
    let lookup_iterations = 1_000_000u64;
    let lookup_hist = Histogram::new();
    let lookup_start = Instant::now();
    for index in 0..lookup_iterations {
        let name = &names[(index as usize) % names.len().max(1)];
        let op = Instant::now();
        let found = commands.command(name.as_str()).is_some();
        lookup_hist.record(op.elapsed());
        std::hint::black_box(found);
    }
    scenarios.push(measure(
        "command_lookup",
        lookup_iterations,
        lookup_start.elapsed(),
        &lookup_hist,
    ));

    // Synthetic event routing (routing table lookup by EventKind).
    let events = EventManager::new();
    let kinds = [
        crate::core::EventKind::Ready,
        crate::core::EventKind::Message,
        crate::core::EventKind::MessageUpdate,
        crate::core::EventKind::MessageDelete,
        crate::core::EventKind::ReactionAdd,
        crate::core::EventKind::VoiceStateUpdate,
        crate::core::EventKind::GuildMemberAddition,
        crate::core::EventKind::InteractionCreate,
    ];
    for count in [10_000u64, 100_000, 1_000_000] {
        let hist = Histogram::new();
        let start = Instant::now();
        for index in 0..count {
            let kind = kinds[(index as usize) % kinds.len()];
            let op = Instant::now();
            let routed = events.route_count(kind);
            hist.record(op.elapsed());
            std::hint::black_box(routed);
        }
        scenarios.push(measure(
            &format!("event_routing_{count}"),
            count,
            start.elapsed(),
            &hist,
        ));
    }

    // XP updates.
    let levels = crate::storage::levels::LevelData::new(
        std::env::temp_dir().join(format!("pookierust-bench-levels-{}", std::process::id())),
    );
    let users: Vec<String> = (0..1_000u64)
        .map(|index| format!("{}", 1_000_000_000_000_000_000u64 + index))
        .collect();
    let xp_iterations = 200_000u64;
    let xp_hist = Histogram::new();
    let xp_start = Instant::now();
    for index in 0..xp_iterations {
        let user = &users[(index as usize) % users.len()];
        let op = Instant::now();
        levels.add_xp(user, true, 4);
        xp_hist.record(op.elapsed());
    }
    scenarios.push(measure(
        "xp_updates",
        xp_iterations,
        xp_start.elapsed(),
        &xp_hist,
    ));
    std::hint::black_box(levels.rank(&users[0]));

    // Bounded message log cache.
    let cache = crate::logs::cache::MessageLogCache::new(2048);
    let cache_iterations = 200_000u64;
    let cache_hist = Histogram::new();
    let cache_start = Instant::now();
    for index in 0..cache_iterations {
        let id = index % 4_096;
        let op = Instant::now();
        if index % 2 == 0 {
            cache.put(snapshot_msg(id));
        } else {
            let found = cache.get(&id.to_string());
            std::hint::black_box(found);
        }
        cache_hist.record(op.elapsed());
    }
    let cache_result = measure(
        "cache_message_log",
        cache_iterations,
        cache_start.elapsed(),
        &cache_hist,
    );
    let cache_stats = json!({
        "entries": cache.size(),
        "hits": cache.hits(),
        "misses": cache.misses(),
        "hitRate": cache.hit_rate(),
    });
    scenarios.push(json!({
        "result": cache_result,
        "stats": cache_stats,
        "images": crate::utils::images::status(),
        "anilist": crate::utils::anilist::status(),
    }));

    // Render cards (bounded blocking pool; queued).
    let render_metrics_before = crate::metrics::snapshot();
    let renders = [
        ("render_rank", 0u8),
        ("render_welcome", 1u8),
        ("render_ship", 2u8),
    ];
    let mut render_latencies = Vec::new();
    for (name, kind) in renders {
        let iterations = 5u64;
        let hist = Histogram::new();
        let started = Instant::now();
        for _ in 0..iterations {
            let op = Instant::now();
            let result = runtime::render(move || match kind {
                0 => crate::ui::card::render_rank(
                    "Benchmark",
                    "benchmark",
                    10,
                    120,
                    4,
                    40,
                    1,
                    2,
                    3,
                    None,
                ),
                1 => crate::ui::card::render_welcome(
                    "Benchmark",
                    "benchmark",
                    42,
                    1_700_000_000,
                    None,
                ),
                _ => crate::ui::card::render_ship("Ala", "Ola", 87, None, None),
            })
            .await;
            hist.record(op.elapsed());
            std::hint::black_box(result.map(|png| png.len()));
        }
        render_latencies.push(measure(name, iterations, started.elapsed(), &hist));
    }
    let render_metrics_after = crate::metrics::snapshot();
    let metric_u64 = |value: &Value, key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
    let render_total_delta = metric_u64(&render_metrics_after, "renderTotal")
        .saturating_sub(metric_u64(&render_metrics_before, "renderTotal"));
    scenarios.push(json!({
        "cards": render_latencies,
        "renderTotalDelta": render_total_delta,
        "renderRejectedDelta": metric_u64(&render_metrics_after, "renderRejected")
            .saturating_sub(metric_u64(&render_metrics_before, "renderRejected")),
        "renderActive": crate::metrics::render_active(),
        "renderPendingMax": render_metrics_after.get("renderPendingMax").cloned().unwrap_or(json!(0)),
    }));

    // Render queue saturation / rejections.
    let reject_before = metric_u64(&crate::metrics::snapshot(), "renderRejected");
    let tasks: Vec<_> = (0..80u64)
        .map(|_| {
            tokio::spawn(async move {
                runtime::render(|| {
                    std::thread::sleep(Duration::from_millis(120));
                    1u8
                })
                .await
                .is_some()
            })
        })
        .collect();
    let queue_start = Instant::now();
    let mut accepted = 0u64;
    for task in tasks {
        if let Ok(true) = task.await {
            accepted += 1;
        }
    }
    let reject_metrics = crate::metrics::snapshot();
    let reject_after = metric_u64(&reject_metrics, "renderRejected");
    scenarios.push(json!({
        "scenario": "render_queue_saturation",
        "submitted": 80,
        "accepted": accepted,
        "rejected": reject_after.saturating_sub(reject_before),
        "elapsedMs": queue_start.elapsed().as_millis(),
        "renderPendingMax": reject_metrics.get("renderPendingMax").cloned().unwrap_or(json!(0)),
    }));

    // SQLite writes.
    let db_dir = std::env::temp_dir().join(format!("pookierust-bench-db-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&db_dir);
    let db_path = db_dir.join("message-logs.db");
    let _ = std::fs::remove_file(&db_path);
    let db = crate::logs::database::MessageLogDatabase::new(&db_path)
        .expect("benchmark sqlite database");
    let batch_size = 100u64;
    let batches = 10u64;
    let sqlite_hist = Histogram::new();
    let sqlite_start = Instant::now();
    let mut total_written = 0u64;
    for batch in 0..batches {
        let snapshots: Vec<_> = (0..batch_size)
            .map(|offset| snapshot_msg(batch * batch_size + offset + 1))
            .collect();
        let op = Instant::now();
        let written = db.save_messages(&snapshots).unwrap_or(0);
        sqlite_hist.record(op.elapsed());
        total_written += written as u64;
    }
    scenarios.push(measure(
        "sqlite_save_batch_100",
        batches,
        sqlite_start.elapsed(),
        &sqlite_hist,
    ));
    scenarios.push(json!({
        "scenario": "sqlite_rows_written",
        "rows": total_written,
        "walBytes": db.wal_bytes(),
    }));
    drop(db);
    let _ = std::fs::remove_dir_all(&db_dir);

    // Serialization: JSON serialize and atomic save.
    #[derive(Default, serde::Serialize, serde::Deserialize)]
    struct BenchPayload {
        entries: Vec<u64>,
    }
    let payload = BenchPayload {
        entries: (0..2_000u64).collect(),
    };
    let serialize_iterations = 10_000u64;
    let serialize_hist = Histogram::new();
    let serialize_start = Instant::now();
    for _ in 0..serialize_iterations {
        let op = Instant::now();
        let text = serde_json::to_string(&payload).unwrap_or_default();
        serialize_hist.record(op.elapsed());
        std::hint::black_box(text.len());
    }
    scenarios.push(measure(
        "json_serialize_2000_entries",
        serialize_iterations,
        serialize_start.elapsed(),
        &serialize_hist,
    ));
    let json_dir =
        std::env::temp_dir().join(format!("pookierust-bench-json-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&json_dir);
    let store: crate::storage::json::JsonData<BenchPayload> =
        crate::storage::json::JsonData::new(json_dir.join("bench.json"));
    store.load();
    let save_iterations = 50u64;
    let save_hist = Histogram::new();
    let save_start = Instant::now();
    for index in 0..save_iterations {
        let op = Instant::now();
        store.write(|data| data.entries.push(index));
        let _ = store.save();
        save_hist.record(op.elapsed());
    }
    scenarios.push(measure(
        "json_atomic_save_2000_entries",
        save_iterations,
        save_start.elapsed(),
        &save_hist,
    ));
    let _ = std::fs::remove_dir_all(&json_dir);

    // Concurrent mixed operations.
    let concurrency = 8usize;
    let per_task = 50_000u64;
    let concurrent_hist = Arc::new(Histogram::new());
    let concurrent_start = Instant::now();
    let mut handles = Vec::with_capacity(concurrency);
    for task_index in 0..concurrency {
        let hist = concurrent_hist.clone();
        let commands = Arc::new(CommandManager::new());
        let command_names = commands.names();
        let task_users = users.clone();
        let cache = cache.clone();
        handles.push(tokio::spawn(async move {
            for index in 0..per_task {
                let user = &task_users[(task_index * 131 + index as usize) % task_users.len()];
                let _ = commands.command(&command_names[(index as usize) % command_names.len()]);
                let op = Instant::now();
                crate::state::state().levels.add_xp(user, true, 1);
                let _ = crate::config_shared();
                if index % 10 == 0 {
                    cache.put(snapshot_msg((task_index as u64) * 100_000 + index));
                }
                hist.record(op.elapsed());
            }
        }));
    }
    for handle in handles {
        let _ = handle.await;
    }
    scenarios.push(measure(
        "concurrent_mixed_8_tasks",
        per_task * concurrency as u64,
        concurrent_start.elapsed(),
        &concurrent_hist,
    ));

    // Soak test: bounded memory growth.
    let soak = if soak_seconds == 0 {
        json!({ "seconds": 0, "skipped": true })
    } else {
        let soak_start = Instant::now();
        let deadline = soak_start + Duration::from_secs(soak_seconds);
        let start_stats = crate::utils::sysinfo::stats();
        let mut peak = start_stats.memory_used;
        let mut cpu_peak = 0.0f32;
        let mut cpu_sum = 0.0f32;
        let mut cpu_samples = 0u64;
        let mut iterations = 0u64;
        let mut last_sample = Instant::now();
        while Instant::now() < deadline {
            for index in 0..200u64 {
                let user = &users[iterations as usize % users.len()];
                crate::state::state().levels.add_xp(user, true, 1);
                let _ = crate::config_shared();
                let _ =
                    commands.command(&names[(iterations as usize + index as usize) % names.len()]);
                cache.put(snapshot_msg(iterations % 8_192));
                if iterations.is_multiple_of(17) {
                    let _ = serde_json::to_string(&json!({
                        "iteration": iterations,
                        "user": user,
                    }));
                }
                iterations += 1;
            }
            if last_sample.elapsed() >= Duration::from_secs(1) {
                last_sample = Instant::now();
                let sample = crate::utils::sysinfo::stats();
                peak = peak.max(sample.memory_used);
                cpu_peak = cpu_peak.max(sample.cpu_percent);
                cpu_sum += sample.cpu_percent;
                cpu_samples += 1;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let end_stats = crate::utils::sysinfo::stats();
        peak = peak.max(end_stats.memory_used);
        cpu_peak = cpu_peak.max(end_stats.cpu_percent);
        cpu_sum += end_stats.cpu_percent;
        cpu_samples += 1;
        let cpu_avg = if cpu_samples > 0 {
            cpu_sum / cpu_samples as f32
        } else {
            0.0
        };
        json!({
            "seconds": soak_seconds,
            "iterations": iterations,
            "rssStart": start_stats.memory_used,
            "rssPeak": peak,
            "rssEnd": end_stats.memory_used,
            "rssGrowth": end_stats.memory_used.saturating_sub(start_stats.memory_used),
            "cpuPeakPercent": (cpu_peak * 10.0).round() / 10.0,
            "cpuAvgPercent": (cpu_avg * 10.0).round() / 10.0,
            "cacheEntries": cache.size(),
            "cacheHitRate": cache.hit_rate(),
            "activeTasks": crate::metrics::runtime_snapshot().get("aliveTasks").cloned().unwrap_or(json!(0)),
        })
    };

    json!({
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "scenarios": scenarios,
        "soak": soak,
        "metrics": crate::metrics::snapshot(),
        "process": {
            "start": crate::utils::sysinfo::stats(),
            "end": crate::utils::sysinfo::stats(),
        },
    })
}
