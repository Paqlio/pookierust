//! Diagnostyka integralności danych (SQLite + pliki JSON) oraz odzyskiwanie po restarcie.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use rusqlite::Connection;
use serde_json::{Value, json};

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn integrity_lines(conn: &Connection, pragma: &str) -> Vec<String> {
    let mut result = Vec::new();
    if let Ok(mut stmt) = conn.prepare(pragma)
        && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0))
    {
        result.extend(rows.flatten());
    }
    result
}

fn sqlite_report() -> Value {
    let Some(conn) = crate::storage::collection::shared_connection() else {
        return json!({
            "available": false,
            "ok": false,
            "error": "Baza SQLite nie została zainicjalizowana.",
        });
    };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    let started = Instant::now();
    let integrity = integrity_lines(&guard, "PRAGMA integrity_check");
    let quick_check = integrity_lines(&guard, "PRAGMA quick_check");
    let foreign_key_rows = {
        let mut count = 0usize;
        if let Ok(mut stmt) = guard.prepare("PRAGMA foreign_key_check") {
            if let Ok(rows) = stmt.query_map([], |_| Ok(())) {
                count = rows.count();
            } else {
                count = 0;
            }
        }
        count
    };
    let journal_mode: String = guard
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap_or_default();
    let page_count: i64 = guard
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .unwrap_or(0);
    let page_size: i64 = guard
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .unwrap_or(0);
    let freelist_count: i64 = guard
        .query_row("PRAGMA freelist_count", [], |row| row.get(0))
        .unwrap_or(0);
    let mut tables = Vec::new();
    let table_names: Vec<String> = {
        let mut names = Vec::new();
        if let Ok(mut stmt) = guard.prepare(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        ) && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0))
        {
            names.extend(rows.flatten());
        }
        names
    };
    for name in table_names {
        let quoted = name.replace('"', "\"\"");
        let count: i64 = guard
            .query_row(&format!("SELECT COUNT(*) FROM \"{quoted}\""), [], |row| {
                row.get(0)
            })
            .unwrap_or(-1);
        tables.push(json!({ "name": name, "rows": count }));
    }
    let path =
        crate::storage::collection::data_dir_path().map(|dir| dir.join("anime-collection.db"));
    let size_bytes = path
        .as_ref()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| meta.len())
        .unwrap_or(0);
    let wal_size_bytes = path
        .as_ref()
        .and_then(|path| {
            let mut wal = path.as_os_str().to_os_string();
            wal.push("-wal");
            std::fs::metadata(std::path::PathBuf::from(wal)).ok()
        })
        .map(|meta| meta.len())
        .unwrap_or(0);
    let integrity_ok = integrity.len() == 1
        && integrity
            .first()
            .is_some_and(|line| line.eq_ignore_ascii_case("ok"));
    json!({
        "available": true,
        "engine": "sqlite",
        "path": path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
        "ok": integrity_ok && foreign_key_rows == 0,
        "integrityCheck": integrity,
        "quickCheck": quick_check,
        "foreignKeyViolations": foreign_key_rows,
        "journalMode": journal_mode,
        "pageCount": page_count,
        "pageSize": page_size,
        "freelistCount": freelist_count,
        "sizeBytes": size_bytes,
        "walSizeBytes": wal_size_bytes,
        "tables": tables,
        "durationMs": started.elapsed().as_millis() as u64,
    })
}

fn json_files_report(data_dir: &Path) -> Value {
    let started = Instant::now();
    let mut files = Vec::new();
    let mut invalid = Vec::new();
    let mut total_bytes = 0u64;
    if let Ok(entries) = std::fs::read_dir(data_dir) {
        let mut paths: Vec<_> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_string();
            let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            total_bytes += size;
            let valid = if size == 0 {
                false
            } else if size > 32 * 1024 * 1024 {
                // Zbyt duży plik, aby parsować przy każdym sprawdzeniu - raportujemy bez walidacji.
                true
            } else {
                match std::fs::read_to_string(&path) {
                    Ok(text) => serde_json::from_str::<Value>(&text).is_ok(),
                    Err(_) => false,
                }
            };
            if !valid {
                invalid.push(name.clone());
            }
            files.push(json!({ "name": name, "bytes": size, "valid": valid }));
        }
    }
    json!({
        "ok": invalid.is_empty(),
        "dataDir": data_dir.display().to_string(),
        "count": files.len(),
        "totalBytes": total_bytes,
        "invalid": invalid,
        "files": files,
        "durationMs": started.elapsed().as_millis() as u64,
    })
}

pub fn report() -> Value {
    let data_dir = crate::state::try_state()
        .map(|state| state.data_dir.clone())
        .unwrap_or_default();
    let sqlite = sqlite_report();
    let json_files = json_files_report(&data_dir);
    let ok = sqlite.get("ok").and_then(Value::as_bool).unwrap_or(false)
        && json_files
            .get("ok")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    json!({
        "ok": ok,
        "checkedAt": now_epoch(),
        "sqlite": sqlite,
        "jsonFiles": json_files,
        "startupRecovery": startup_recovery(),
    })
}

static RECOVERY: OnceLock<Value> = OnceLock::new();

fn startup_recovery() -> Value {
    RECOVERY.get().cloned().unwrap_or(Value::Null)
}

/// Jednorazowe porządkowanie po restarcie: wygasłe karty kolekcji, wygasłe efekty/rezerwacje,
/// rozliczenie aukcji, których czas minął podczas niedostępności bota.
pub fn run_startup_recovery() -> Value {
    let computed = RECOVERY.get_or_init(|| {
        let started = Instant::now();
        let now = now_epoch();
        let expired_rolls = crate::storage::collection::expire_stale_rolls(None, now);
        crate::storage::progression::tick(now);
        json!({
            "ranAt": now,
            "ok": true,
            "expiredRolls": expired_rolls,
            "durationMs": started.elapsed().as_millis() as u64,
        })
    });
    computed.clone()
}
