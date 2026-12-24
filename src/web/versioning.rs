#![allow(clippy::collapsible_if)]
use rusqlite::{OptionalExtension, params};
use serde_json::{Map, Value, json};

fn conn() -> Option<&'static std::sync::Mutex<rusqlite::Connection>> {
    crate::storage::collection::shared_connection()
}

fn ensure(guard: &rusqlite::Connection) {
    let _ = guard.execute_batch(
        "CREATE TABLE IF NOT EXISTS config_versions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            guild_id TEXT NOT NULL,
            version INTEGER NOT NULL,
            actor_id TEXT NOT NULL DEFAULT '',
            module TEXT NOT NULL,
            snapshot_json TEXT NOT NULL,
            changes_json TEXT NOT NULL DEFAULT '[]',
            reason TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            UNIQUE(guild_id, version)
        );
        CREATE INDEX IF NOT EXISTS idx_config_versions_guild ON config_versions(guild_id, module, version DESC);",
    );
}

fn flatten(value: &Value, prefix: &str, out: &mut Map<String, Value>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if child.is_object() {
                    flatten(child, &path, out);
                } else {
                    out.insert(path, child.clone());
                }
            }
        }
        _ if !prefix.is_empty() => {
            out.insert(prefix.to_string(), value.clone());
        }
        _ => {}
    }
}

pub fn diff(old: &Value, new: &Value) -> Vec<Value> {
    let mut left = Map::new();
    let mut right = Map::new();
    flatten(old, "", &mut left);
    flatten(new, "", &mut right);
    let mut keys: Vec<String> = left.keys().chain(right.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    let mut changes = Vec::new();
    for key in keys {
        let before = left.get(&key).cloned().unwrap_or(Value::Null);
        let after = right.get(&key).cloned().unwrap_or(Value::Null);
        if before != after {
            changes.push(json!({ "key": key, "before": before, "after": after }));
        }
    }
    changes
}

pub fn record(guild_id: &str, actor_id: &str, module: &str, before: &Value, after: &Value, reason: &str) -> i64 {
    let changes = diff(before, after);
    if changes.is_empty() {
        return 0;
    }
    let Some(conn) = conn() else { return 0 };
    let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    ensure(&guard);
    let tx = match guard.transaction() {
        Ok(tx) => tx,
        Err(_) => return 0,
    };
    let version: i64 = tx
        .query_row("SELECT COALESCE(MAX(version),0)+1 FROM config_versions WHERE guild_id=?1", params![guild_id], |r| r.get(0))
        .unwrap_or(1);
    let now = chrono::Utc::now().timestamp();
    let _ = tx.execute(
        "INSERT INTO config_versions(guild_id,version,actor_id,module,snapshot_json,changes_json,reason,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![guild_id, version, actor_id, module, after.to_string(), Value::Array(changes).to_string(), reason, now],
    );
    let _ = tx.commit();
    version
}

pub fn history(guild_id: &str, module: Option<&str>, limit: usize, offset: usize) -> (Vec<Value>, i64) {
    let Some(conn) = conn() else { return (Vec::new(), 0) };
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    ensure(&guard);
    let module = module.unwrap_or("");
    let total: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM config_versions WHERE guild_id=?1 AND (?2='' OR module=?2)",
            params![guild_id, module],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut items = Vec::new();
    if let Ok(mut stmt) = guard.prepare(
        "SELECT version,actor_id,module,changes_json,reason,created_at FROM config_versions WHERE guild_id=?1 AND (?2='' OR module=?2) ORDER BY version DESC LIMIT ?3 OFFSET ?4",
    ) {
        if let Ok(rows) = stmt.query_map(params![guild_id, module, limit as i64, offset as i64], |r| {
            Ok(json!({
                "version": r.get::<_, i64>(0)?,
                "actorId": r.get::<_, String>(1)?,
                "module": r.get::<_, String>(2)?,
                "changes": serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or(json!([])),
                "reason": r.get::<_, String>(4)?,
                "createdAt": r.get::<_, i64>(5)?,
            }))
        }) {
            items.extend(rows.flatten());
        }
    }
    (items, total)
}

pub fn version(guild_id: &str, version: i64) -> Option<Value> {
    let conn = conn()?;
    let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
    ensure(&guard);
    guard
        .query_row(
            "SELECT version,actor_id,module,snapshot_json,changes_json,reason,created_at FROM config_versions WHERE guild_id=?1 AND version=?2",
            params![guild_id, version],
            |r| {
                Ok(json!({
                    "version": r.get::<_, i64>(0)?,
                    "actorId": r.get::<_, String>(1)?,
                    "module": r.get::<_, String>(2)?,
                    "snapshot": serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or(Value::Null),
                    "changes": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or(json!([])),
                    "reason": r.get::<_, String>(5)?,
                    "createdAt": r.get::<_, i64>(6)?,
                }))
            },
        )
        .optional()
        .ok()
        .flatten()
}
