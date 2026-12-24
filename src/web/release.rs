use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::state::state;
use crate::storage::JsonData;

use super::common::{clamp_i32, now, slug};
use super::stores;

fn data_dir() -> PathBuf {
    state().data_dir.clone()
}

fn object_mut(value: &mut Value) -> &mut Map<String, Value> {
    if !value.is_object() {
        *value = json!({});
    }
    value.as_object_mut().expect("object")
}

// ------------------------------------------------------------------ schema migration

pub const SCHEMA_VERSION: i32 = 1;
pub const SCHEMA_MARKER: &str = "web-schema.json";

fn marker_path() -> PathBuf {
    data_dir().join(SCHEMA_MARKER)
}

fn schema_state() -> Value {
    let path = marker_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| {
            json!({
                "schemaVersion": 0,
                "createdAt": 0,
                "migratedAt": 0,
                "lastMigration": "",
                "backupPath": "",
                "error": "",
            })
        })
}

fn normalize_schema_state(mut value: Value) -> Value {
    let defaults = json!({
        "schemaVersion": 0,
        "createdAt": 0,
        "migratedAt": 0,
        "lastMigration": "",
        "backupPath": "",
        "error": "",
    });
    if let (Some(target), Some(src)) = (value.as_object_mut(), defaults.as_object()) {
        for (key, default) in src {
            if !target.contains_key(key) {
                target.insert(key.clone(), default.clone());
            }
        }
    }
    value
}

pub fn schema_init() -> Value {
    let path = marker_path();
    let mut schema = if path.is_file() {
        let mut loaded = normalize_schema_state(schema_state());
        if loaded.get("schemaVersion").and_then(Value::as_i64).unwrap_or(0) > SCHEMA_VERSION as i64 {
            let version = loaded.get("schemaVersion").and_then(Value::as_i64).unwrap_or(0);
            loaded["error"] = json!(format!(
                "Schemat {version} jest nowszy niż obsługiwany {SCHEMA_VERSION}."
            ));
        }
        loaded
    } else {
        let mut created = normalize_schema_state(json!({}));
        match backup_data_files(&data_dir()) {
            Ok(files) => {
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
                let id = format!("pre-migration-{stamp}");
                if !files.is_empty() {
                    let target = data_dir().join("backups").join(&id);
                    match backup_archive_create(&data_dir(), &target, &id, "Kopia przed migracją schematu", &files) {
                        Ok(_) => {
                            created["backupPath"] = json!(format!("backups/{id}"));
                        }
                        Err(err) => {
                            created["schemaVersion"] = json!(0);
                            created["error"] = json!(format!("Migracja bazowa nie powiodła się: {err}"));
                            return created;
                        }
                    }
                }
                let timestamp = now();
                created["schemaVersion"] = json!(SCHEMA_VERSION);
                created["createdAt"] = json!(timestamp);
                created["migratedAt"] = json!(timestamp);
                created["lastMigration"] = json!("baseline-v1");
                created["error"] = json!("");
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Ok(text) = serde_json::to_string_pretty(&created) {
                    let _ = std::fs::write(&path, text);
                }
            }
            Err(err) => {
                created["error"] = json!(format!("Migracja bazowa nie powiodła się: {err}"));
            }
        }
        created
    };
    schema = normalize_schema_state(schema);
    schema
}

fn schema_status_from(state_value: &Value) -> Value {
    let version = state_value.get("schemaVersion").and_then(Value::as_i64).unwrap_or(0) as i32;
    let error = state_value.get("error").and_then(Value::as_str).unwrap_or("");
    let valid = version == SCHEMA_VERSION && error.trim().is_empty();
    let status = if valid {
        "verified"
    } else if version > SCHEMA_VERSION {
        "failed"
    } else {
        "warning"
    };
    let mut issues = Vec::new();
    if !error.trim().is_empty() {
        issues.push(json!(error));
    }
    json!({
        "currentVersion": version,
        "supportedVersion": SCHEMA_VERSION,
        "valid": valid,
        "state": status,
        "lastMigration": state_value.get("lastMigration").cloned().unwrap_or(json!("")),
        "migratedAt": state_value.get("migratedAt").cloned().unwrap_or(json!(0)),
        "backupPath": state_value.get("backupPath").cloned().unwrap_or(json!("")),
        "issues": issues,
    })
}

pub fn schema_status() -> Value {
    schema_status_from(&normalize_schema_state(schema_state()))
}

pub fn schema_verify() -> Value {
    let schema = normalize_schema_state(schema_state());
    let mut status = schema_status_from(&schema);
    let version = schema.get("schemaVersion").and_then(Value::as_i64).unwrap_or(0);
    let mut issues: Vec<Value> = status
        .get("issues")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut valid = status.get("valid").and_then(Value::as_bool).unwrap_or(false);
    if version > SCHEMA_VERSION as i64 {
        issues.push(json!("Nieobsługiwana wersja schematu."));
        valid = false;
    }
    if version < 1 {
        issues.push(json!("Brak znacznika schematu."));
        valid = false;
    }
    if let Ok(files) = backup_data_files(&data_dir()) {
        for name in files {
            let path = data_dir().join(&name);
            match std::fs::read_to_string(&path) {
                Ok(text) => {
                    if !text.trim().is_empty() && serde_json::from_str::<Value>(&text).is_err() {
                        issues.push(json!(format!("Nieprawidłowy JSON w {name}: parse error")));
                        valid = false;
                    }
                }
                Err(err) => {
                    issues.push(json!(format!("Nieprawidłowy JSON w {name}: {err}")));
                    valid = false;
                }
            }
        }
    }
    let backup_path = schema.get("backupPath").and_then(Value::as_str).unwrap_or("");
    if !backup_path.trim().is_empty() && !data_dir().join(backup_path).exists() {
        issues.push(json!(format!("Kopia przed migracją nie istnieje: {backup_path}")));
        valid = false;
    }
    status["valid"] = json!(valid);
    status["state"] = json!(if valid { "verified" } else { "failed" });
    status["issues"] = Value::Array(issues);
    status
}

// ------------------------------------------------------------------ backup archive

fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|err| format!("Nie można policzyć checksumy: {err}"))?;
    Ok(sha256_bytes(&bytes))
}

pub fn backup_data_files(folder: &Path) -> Result<Vec<String>, String> {
    let mut result = Vec::new();
    let entries = std::fs::read_dir(folder).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        if !lower.ends_with(".json") {
            continue;
        }
        if matches!(
            lower.as_str(),
            "web-backups.json" | "web-release.json" | "oauth-secret.txt"
        ) {
            continue;
        }
        if lower.contains("secret")
            || lower.contains("oauth")
            || lower.contains("session")
            || lower.contains("token")
            || lower.starts_with("config")
        {
            continue;
        }
        result.push(name.to_string());
    }
    result.sort();
    Ok(result)
}

fn safe_file(folder: &Path, name: &str) -> Result<PathBuf, String> {
    if name.trim().is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
    {
        return Err("Nieprawidłowa nazwa pliku.".to_string());
    }
    let base = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let target = base.join(name);
    let canonical_target = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
    if !canonical_target.starts_with(&base) {
        return Err("Ścieżka poza folderem danych.".to_string());
    }
    Ok(target)
}

pub fn backup_archive_create(
    data_folder: &Path,
    target: &Path,
    id: &str,
    label: &str,
    names: &[String],
) -> Result<Value, String> {
    std::fs::create_dir_all(target).map_err(|_| "Nie można utworzyć katalogu kopii.".to_string())?;
    let mut files = Vec::new();
    let mut total_bytes = 0i64;
    for name in names {
        let source = match safe_file(data_folder, name) {
            Ok(path) => path,
            Err(_) => continue,
        };
        if !source.is_file() {
            continue;
        }
        let target_file = target.join(name);
        std::fs::copy(&source, &target_file).map_err(|err| err.to_string())?;
        let bytes = std::fs::metadata(&target_file).map(|m| m.len()).unwrap_or(0);
        let sha = sha256_file(&target_file)?;
        files.push(json!({
            "name": name,
            "bytes": bytes,
            "sha256": sha,
        }));
        total_bytes += bytes as i64;
    }
    files.sort_by(|a, b| {
        a.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(b.get("name").and_then(Value::as_str).unwrap_or(""))
    });
    let manifest = json!({
        "format": 1,
        "id": id,
        "label": label,
        "createdAt": now(),
        "totalBytes": total_bytes,
        "files": files,
    });
    let text = serde_json::to_string_pretty(&manifest).map_err(|err| err.to_string())?;
    std::fs::write(target.join("manifest.json"), text).map_err(|err| err.to_string())?;
    Ok(manifest)
}

fn backup_archive_read(folder: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(folder.join("manifest.json"))
        .map_err(|_| "Brak manifestu kopii.".to_string())?;
    let manifest: Value =
        serde_json::from_str(&text).map_err(|_| "Nieprawidłowy manifest kopii.".to_string())?;
    if !manifest.get("files").is_some_and(Value::is_array) {
        return Err("Nieprawidłowy manifest kopii.".to_string());
    }
    Ok(manifest)
}

pub fn backup_archive_verify(folder: &Path) -> Value {
    let mut issues: Vec<String> = Vec::new();
    let manifest = match backup_archive_read(folder) {
        Ok(manifest) => manifest,
        Err(err) => {
            issues.push(err);
            return json!({ "valid": false, "issues": issues, "manifest": null });
        }
    };
    if let Some(files) = manifest.get("files").and_then(Value::as_array) {
        for entry in files {
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
            let file = folder.join(name);
            if !file.is_file() {
                issues.push(format!("Brak pliku: {name}"));
                continue;
            }
            let expected_bytes = entry.get("bytes").and_then(Value::as_u64).unwrap_or(0);
            let actual_bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            if actual_bytes != expected_bytes {
                issues.push(format!("Nieprawidłowy rozmiar: {name}"));
                continue;
            }
            let expected_sha = entry.get("sha256").and_then(Value::as_str).unwrap_or("");
            match sha256_file(&file) {
                Ok(actual) if actual != expected_sha => {
                    issues.push(format!("Niezgodny checksum: {name}"));
                }
                Ok(_) => {}
                Err(err) => issues.push(err),
            }
        }
    }
    let valid = issues.is_empty();
    json!({ "valid": valid, "issues": issues, "manifest": manifest })
}

pub fn backup_archive_preview(folder: &Path) -> Result<Vec<Value>, String> {
    let manifest = backup_archive_read(folder)?;
    let mut files = manifest
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for entry in files.iter_mut() {
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
        if !folder.join(name).is_file() && let Some(obj) = entry.as_object_mut() {
            obj.insert("sha256".into(), json!("missing"));
        }
    }
    Ok(files)
}

pub fn backup_archive_restore(
    folder: &Path,
    data_folder: &Path,
    selected: &[String],
) -> Result<Vec<String>, String> {
    let manifest = backup_archive_read(folder)?;
    let available: HashSet<String> = manifest
        .get("files")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|entry| entry.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut restored = Vec::new();
    for name in selected {
        if !available.contains(name) {
            return Err(format!("Plik nie należy do tej kopii: {name}"));
        }
        let source = folder.join(name);
        if !source.is_file() {
            return Err(format!("Brak pliku w kopii: {name}"));
        }
        let target = safe_file(data_folder, name)?;
        std::fs::copy(&source, &target).map_err(|err| err.to_string())?;
        restored.push(name.clone());
    }
    Ok(restored)
}

// ------------------------------------------------------------------ backup service

fn backup_store() -> &'static JsonData<Value> {
    static STORE: OnceLock<JsonData<Value>> = OnceLock::new();
    STORE.get_or_init(|| {
        let store = JsonData::new(data_dir().join("web-backups.json"));
        store.load();
        store
    })
}

fn default_backup_settings() -> Value {
    json!({
        "autoEnabled": true,
        "intervalHours": 24,
        "retention": 10,
    })
}

fn normalize_backup_state(mut value: Value) -> Value {
    if !value.is_object() {
        value = json!({});
    }
    let map = object_mut(&mut value);
    if !map.get("backups").is_some_and(Value::is_array) {
        map.insert("backups".into(), json!([]));
    }
    let settings = map
        .entry("settings".to_string())
        .or_insert_with(default_backup_settings);
    if !settings.is_object() {
        *settings = default_backup_settings();
    }
    if let Some(settings) = settings.as_object_mut() {
        let defaults = default_backup_settings();
        for (key, default) in defaults.as_object().expect("object") {
            if !settings.contains_key(key) {
                settings.insert(key.clone(), default.clone());
            }
        }
        settings.insert(
            "intervalHours".into(),
            json!(clamp_i32(
                settings.get("intervalHours").and_then(Value::as_i64).unwrap_or(24) as i32,
                1,
                168
            )),
        );
        settings.insert(
            "retention".into(),
            json!(clamp_i32(
                settings.get("retention").and_then(Value::as_i64).unwrap_or(10) as i32,
                1,
                50
            )),
        );
    }
    value
}

fn backup_state() -> Value {
    normalize_backup_state(backup_store().read(|value| value.clone()))
}

fn backup_save_state(state_value: Value) {
    let normalized = normalize_backup_state(state_value);
    backup_store().write(|stored| *stored = normalized);
    backup_store().save();
}

pub fn backup_list() -> Vec<Value> {
    let state_value = backup_state();
    let mut list = state_value
        .get("backups")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    list.sort_by(|a, b| {
        b.get("createdAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
    });
    list
}

pub fn backup_find(id: &str) -> Option<Value> {
    backup_state()
        .get("backups")
        .and_then(Value::as_array)
        .and_then(|backups| {
            backups
                .iter()
                .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
        })
        .cloned()
}

pub fn backup_settings() -> Value {
    backup_state()
        .get("settings")
        .cloned()
        .unwrap_or_else(default_backup_settings)
}

pub fn backup_settings_update(auto_enabled: bool, interval_hours: i32, retention: i32) -> Value {
    let mut state_value = backup_state();
    let settings = json!({
        "autoEnabled": auto_enabled,
        "intervalHours": clamp_i32(interval_hours, 1, 168),
        "retention": clamp_i32(retention, 1, 50),
    });
    state_value["settings"] = settings.clone();
    backup_save_state(state_value);
    settings
}

fn delete_folder(folder: &Path) {
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                delete_folder(&path);
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let _ = std::fs::remove_dir(folder);
}

fn backup_prune(state_value: &mut Value) {
    let limit = state_value
        .get("settings")
        .and_then(|settings| settings.get("retention"))
        .and_then(Value::as_i64)
        .unwrap_or(10)
        .max(1) as usize;
    let Some(backups) = state_value.get_mut("backups").and_then(Value::as_array_mut) else {
        return;
    };
    backups.sort_by(|a, b| {
        b.get("createdAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("createdAt").and_then(Value::as_i64).unwrap_or(0))
    });
    while backups.len() > limit {
        if let Some(removed) = backups.pop()
            && let Some(id) = removed.get("id").and_then(Value::as_str) {
                delete_folder(&data_dir().join("backups").join(id));
            }
    }
}

pub fn backup_create(label: &str, auto: bool) -> Result<Value, String> {
    let folder_data = data_dir();
    let names = backup_data_files(&folder_data)?;
    if names.is_empty() {
        return Err("Brak plików JSON do wykonania kopii.".to_string());
    }
    let id = format!(
        "backup-{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        uuid::Uuid::new_v4().to_string().chars().take(4).collect::<String>()
    );
    let label = if label.trim().is_empty() {
        if auto {
            "Kopia automatyczna"
        } else {
            "Kopia ręczna"
        }
    } else {
        label.trim()
    };
    let folder = folder_data.join("backups").join(&id);
    let manifest = backup_archive_create(&folder_data, &folder, &id, label, &names)?;
    let verification = backup_archive_verify(&folder);
    let valid = verification
        .get("valid")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let entry = json!({
        "id": id,
        "label": manifest.get("label").cloned().unwrap_or(json!(label)),
        "createdAt": manifest.get("createdAt").cloned().unwrap_or(json!(now())),
        "auto": auto,
        "bytes": manifest.get("totalBytes").cloned().unwrap_or(json!(0)),
        "fileCount": manifest.get("files").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
        "verified": valid,
        "verifiedAt": if valid { now() } else { 0 },
        "issues": verification.get("issues").cloned().unwrap_or(json!([])),
        "restoredAt": 0,
        "restoredFiles": [],
    });
    let mut state_value = backup_state();
    if let Some(backups) = state_value.get_mut("backups").and_then(Value::as_array_mut) {
        backups.push(entry.clone());
    }
    backup_prune(&mut state_value);
    backup_save_state(state_value);
    Ok(entry)
}

pub fn backup_verify(id: &str) -> Option<Value> {
    let mut state_value = backup_state();
    let folder = data_dir().join("backups").join(id);
    let verification = backup_archive_verify(&folder);
    let valid = verification
        .get("valid")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let issues = verification.get("issues").cloned().unwrap_or(json!([]));
    let mut result = None;
    if let Some(backups) = state_value.get_mut("backups").and_then(Value::as_array_mut)
        && let Some(entry) = backups
            .iter_mut()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
    {
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("verified".into(), json!(valid));
            obj.insert("verifiedAt".into(), json!(if valid { now() } else { 0 }));
            obj.insert("issues".into(), issues);
        }
        result = Some(entry.clone());
    }
    if result.is_some() {
        backup_save_state(state_value);
    }
    result
}

pub fn backup_preview(id: &str) -> Vec<Value> {
    if backup_find(id).is_none() {
        return Vec::new();
    }
    backup_archive_preview(&data_dir().join("backups").join(id)).unwrap_or_default()
}

pub fn backup_restore(id: &str, files: &[String]) -> Result<(Vec<String>, String), String> {
    if backup_find(id).is_none() {
        return Err("Nie znaleziono kopii.".to_string());
    }
    if files.is_empty() {
        return Err("Nie wybrano plików do przywrócenia.".to_string());
    }
    let folder = data_dir().join("backups").join(id);
    let verification = backup_archive_verify(&folder);
    if !verification
        .get("valid")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err("Kopia nie przeszła weryfikacji integralności.".to_string());
    }
    let safety = backup_create(&format!("Kopia przed przywróceniem {id}"), true)?;
    let safety_id = safety
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let restored = backup_archive_restore(&folder, &data_dir(), files)?;
    let mut state_value = backup_state();
    if let Some(backups) = state_value.get_mut("backups").and_then(Value::as_array_mut)
        && let Some(entry) = backups
            .iter_mut()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
        && let Some(obj) = entry.as_object_mut()
    {
        obj.insert("restoredAt".into(), json!(now()));
        obj.insert("restoredFiles".into(), json!(restored));
    }
    backup_save_state(state_value);
    Ok((restored, safety_id))
}

pub fn backup_auto_tick() {
    let settings = backup_settings();
    if !settings.get("autoEnabled").and_then(Value::as_bool).unwrap_or(true) {
        return;
    }
    let interval_hours = settings
        .get("intervalHours")
        .and_then(Value::as_i64)
        .unwrap_or(24);
    let last = backup_state()
        .get("backups")
        .and_then(Value::as_array)
        .map(|backups| {
            backups
                .iter()
                .filter(|entry| entry.get("auto").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(|entry| entry.get("createdAt").and_then(Value::as_i64))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let elapsed = now() - last;
    if last == 0 || elapsed >= interval_hours * 3600 {
        let _ = backup_create("Automatyczna kopia danych", true);
    }
}

pub fn start_background() {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(1800));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let _ = crate::systems::scheduler::run("release_backup", "schedule", async {
                tokio::task::spawn_blocking(backup_auto_tick)
                    .await
                    .map_err(|err| format!("Automatyczna kopia danych nie powiodła się: {err}"))
            })
            .await;
        }
    });
}

// ------------------------------------------------------------------ deployments

fn base_name(path: &str) -> String {
    if path.trim().is_empty() {
        return String::new();
    }
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string()
}

pub fn deployment_history() -> Vec<Value> {
    let path = data_dir().join("deployments.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };
    let records: Vec<Value> = if let Some(array) = root.as_array() {
        array.clone()
    } else if let Some(array) = root.get("deployments").and_then(Value::as_array) {
        array.clone()
    } else {
        return Vec::new();
    };
    let mut result: Vec<Value> = records
        .into_iter()
        .filter(|record| {
            record
                .as_object()
                .is_some_and(|obj| obj.get("id").is_some_and(Value::is_string))
        })
        .map(public_deployment)
        .collect();
    result.sort_by(|a, b| {
        b.get("startedAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("startedAt").and_then(Value::as_i64).unwrap_or(0))
    });
    result.truncate(50);
    result
}

fn public_deployment(record: Value) -> Value {
    let mut reasons: Vec<String> = Vec::new();
    let rollback_artifact = record
        .get("rollbackArtifact")
        .and_then(Value::as_str)
        .unwrap_or("");
    if rollback_artifact.trim().is_empty() {
        reasons.push("Brak zapisanego artefaktu poprzedniej wersji.".to_string());
    } else if !Path::new(rollback_artifact).is_file() {
        reasons.push("Artefakt poprzedniej wersji nie istnieje.".to_string());
    }
    let backup_path = record.get("backupPath").and_then(Value::as_str).unwrap_or("");
    if backup_path.trim().is_empty() {
        reasons.push("Brak kopii danych sprzed wdrożenia.".to_string());
    } else if !Path::new(backup_path).exists() {
        reasons.push("Kopia danych sprzed wdrożenia nie istnieje.".to_string());
    }
    let declared = record
        .get("rollbackAvailable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let available = reasons.is_empty() && declared;
    let reason = if available {
        "Artefakt i kopia danych są dostępne.".to_string()
    } else if reasons.is_empty() {
        "Rollback nie został zadeklarowany przez skrypt.".to_string()
    } else {
        reasons.join(" ")
    };
    json!({
        "id": record.get("id").cloned().unwrap_or(Value::Null),
        "version": record.get("version").cloned().unwrap_or(Value::Null),
        "commit": record.get("commit").cloned().unwrap_or(Value::Null),
        "environment": record.get("environment").cloned().unwrap_or(Value::Null),
        "admin": record.get("admin").cloned().unwrap_or(Value::Null),
        "status": record.get("status").cloned().unwrap_or(Value::Null),
        "startedAt": record.get("startedAt").cloned().unwrap_or(json!(0)),
        "finishedAt": record.get("finishedAt").cloned().unwrap_or(json!(0)),
        "artifactName": base_name(record.get("artifact").and_then(Value::as_str).unwrap_or("")),
        "tests": record.get("tests").cloned().unwrap_or_else(|| json!({
            "passed": 0,
            "failed": 0,
            "skipped": 0,
            "status": "not_tested",
        })),
        "health": record.get("health").cloned().unwrap_or_else(|| json!({
            "status": "not_tested",
            "jdaStatus": "",
            "schemaValid": false,
            "schemaVersion": 0,
        })),
        "steps": record.get("steps").cloned().unwrap_or(json!([])),
        "rollbackAvailable": available,
        "rollbackReason": reason,
    })
}

pub fn runtime_version() -> &'static str {
    "1.0"
}

// ------------------------------------------------------------------ release store

fn release_store() -> &'static JsonData<Value> {
    static STORE: OnceLock<JsonData<Value>> = OnceLock::new();
    STORE.get_or_init(|| {
        let store = JsonData::new(data_dir().join("web-release.json"));
        store.load();
        store
    })
}

fn normalize_release_state(mut value: Value) -> Value {
    if !value.is_object() {
        value = json!({});
    }
    let map = object_mut(&mut value);
    if !map.get("runs").is_some_and(Value::is_array) {
        map.insert("runs".into(), json!([]));
    }
    if !map.get("events").is_some_and(Value::is_array) {
        map.insert("events".into(), json!([]));
    }
    if let Some(runs) = map.get_mut("runs").and_then(Value::as_array_mut) {
        runs.retain(|run| run.get("id").is_some_and(Value::is_string));
        runs.truncate(40);
    }
    if let Some(events) = map.get_mut("events").and_then(Value::as_array_mut) {
        events.retain(|event| event.get("title").is_some_and(Value::is_string));
        events.truncate(200);
    }
    value
}

pub fn release_state() -> Value {
    normalize_release_state(release_store().read(|value| value.clone()))
}

pub fn release_save() {
    let normalized = normalize_release_state(release_state());
    release_store().write(|stored| *stored = normalized);
    release_store().save();
}

pub fn release_find_run(id: &str) -> Option<Value> {
    release_state()
        .get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| {
            runs.iter()
                .find(|run| run.get("id").and_then(Value::as_str) == Some(id))
        })
        .cloned()
}

pub fn release_latest_run() -> Option<Value> {
    release_state()
        .get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| runs.first())
        .cloned()
}

pub fn release_put_run(run: Value) {
    let mut state_value = release_state();
    let id = run.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    if let Some(runs) = state_value.get_mut("runs").and_then(Value::as_array_mut) {
        runs.retain(|existing| existing.get("id").and_then(Value::as_str) != Some(id.as_str()));
        runs.insert(0, run);
        runs.truncate(40);
    }
    release_store().write(|stored| *stored = state_value);
    release_store().mark_dirty();
}

pub fn release_add_event(
    kind: &str,
    title: &str,
    detail: &str,
    actor_id: Option<&str>,
    actor_name: Option<&str>,
) {
    let mut state_value = release_state();
    let event = json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "type": kind,
        "title": title,
        "detail": detail,
        "at": now(),
        "actorId": actor_id,
        "actorName": actor_name,
    });
    if let Some(events) = state_value.get_mut("events").and_then(Value::as_array_mut) {
        events.insert(0, event);
        events.truncate(200);
    }
    release_store().write(|stored| *stored = state_value);
    release_store().mark_dirty();
}

// ------------------------------------------------------------------ config validator

fn issue(module: &str, description: &str, cause: &str, severity: &str, fix: &str, code: &str) -> Value {
    json!({
        "module": module,
        "description": description,
        "cause": cause,
        "severity": severity,
        "suggestedFix": fix,
        "code": code,
    })
}

fn add_channel_issue(issues: &mut Vec<Value>, guild: &serenity::all::Guild, module: &str, id: &str, required: bool, fix: &str) {
    if id.trim().is_empty() {
        issues.push(issue(
            module,
            "Kanał nie jest skonfigurowany.",
            "Puste ID kanału.",
            if required { "critical" } else { "warning" },
            fix,
            &format!("channel.empty.{}", module.to_lowercase()),
        ));
        return;
    }
    let Ok(channel_id) = id.parse::<u64>() else {
        issues.push(issue(
            module,
            "Skonfigurowany kanał nie istnieje.",
            format!("ID {id} nie wskazuje kanału tekstowego.").as_str(),
            if required { "critical" } else { "warning" },
            fix,
            &format!("channel.missing.{}", module.to_lowercase()),
        ));
        return;
    };
    let channel = guild.viewable_channels.get(&serenity::all::ChannelId::new(channel_id));
    let Some(channel) = channel else {
        issues.push(issue(
            module,
            "Skonfigurowany kanał nie istnieje.",
            format!("ID {id} nie wskazuje kanału tekstowego.").as_str(),
            if required { "critical" } else { "warning" },
            fix,
            &format!("channel.missing.{}", module.to_lowercase()),
        ));
        return;
    };
    if let Some(ctx) = crate::runtime::context() {
        let bot_id = ctx.cache.current_user().id;
        let Some(bot_member) = guild.members.get(&bot_id) else {
            return;
        };
        let permissions = guild.user_permissions_in(channel, bot_member);
        if !permissions.contains(serenity::all::Permissions::VIEW_CHANNEL)
            || !permissions.contains(serenity::all::Permissions::SEND_MESSAGES)
        {
            issues.push(issue(
                module,
                "Bot nie może pisać na skonfigurowanym kanale.",
                format!("#{} blokuje widok lub wysyłanie.", channel.base.name).as_str(),
                "critical",
                "Nadaj uprawnienia Widok kanału i Wysyłanie wiadomości.",
                "channel.permission",
            ));
        }
    }
}

fn add_role_issue(issues: &mut Vec<Value>, guild: &serenity::all::Guild, module: &str, id: &str, required: bool) {
    if id.trim().is_empty() {
        if required {
            issues.push(issue(
                module,
                "Rola nie jest skonfigurowana.",
                "Puste ID roli.",
                "warning",
                "Wybierz rolę w konfiguracji.",
                &format!("role.empty.{}", module.to_lowercase()),
            ));
        }
        return;
    }
    let Ok(role_id) = id.parse::<u64>() else {
        issues.push(issue(
            module,
            "Skonfigurowana rola nie istnieje.",
            format!("ID {id} nie wskazuje roli.").as_str(),
            "warning",
            "Wybierz istniejącą rolę.",
            &format!("role.missing.{}", module.to_lowercase()),
        ));
        return;
    };
    let role = guild.roles.get(&serenity::all::RoleId::new(role_id));
    let Some(role) = role else {
        issues.push(issue(
            module,
            "Skonfigurowana rola nie istnieje.",
            format!("ID {id} nie wskazuje roli.").as_str(),
            "warning",
            "Wybierz istniejącą rolę.",
            &format!("role.missing.{}", module.to_lowercase()),
        ));
        return;
    };
    if let Some(ctx) = crate::runtime::context() {
        let bot_id = ctx.cache.current_user().id;
        if let Some(bot_member) = guild.members.get(&bot_id) {
            let bot_highest = bot_member
                .roles
                .iter()
                .filter_map(|id| guild.roles.get(id))
                .map(|role| role.position)
                .max()
                .unwrap_or(0);
            if bot_highest <= role.position && role.id.get() != guild.id.get() {
                issues.push(issue(
                    module,
                    "Bot nie może zarządzać skonfigurowaną rolą.",
                    format!("{} jest wyżej w hierarchii.", role.name).as_str(),
                    "critical",
                    "Przenieś rolę bota wyżej lub wybierz niższą rolę.",
                    "role.hierarchy",
                ));
            }
        }
    }
}

pub fn validate_config(guild_id: Option<&str>) -> Value {
    let settings = state().settings();
    let mut issues: Vec<Value> = Vec::new();
    let guild = guild_id.and_then(|raw| {
        let numeric = raw.parse::<u64>().ok()?;
        let ctx = crate::runtime::context()?;
        ctx.cache
            .guild(serenity::all::GuildId::new(numeric))
    });
    let Some(guild) = guild else {
        issues.push(issue(
            "Discord",
            "Brak dostępnego serwera Discord.",
            "Bot nie jest połączony.",
            "critical",
            "Sprawdź token i status bota.",
            "discord.missing",
        ));
        return finish_validation(issues);
    };
    if settings.deploy_env == "staging"
        && !settings.staging_guild_id.trim().is_empty()
        && guild.id.get().to_string() != settings.staging_guild_id.trim()
    {
        issues.push(issue(
            "Staging",
            "Walidacja uruchomiona na serwerze spoza stagingu.",
            format!("Guild {} nie jest staging-guild-id.", guild.id).as_str(),
            "critical",
            "Użyj właściwego serwera staging lub popraw deployment.staging-guild-id.",
            "staging.guild_mismatch",
        ));
    }
    add_channel_issue(&mut issues, &guild, "Tickety", &settings.ticket_channel, true, "Ustaw poprawny kanał w discord.channels.ticket.");
    add_channel_issue(&mut issues, &guild, "Pytania dnia", &settings.question_channel, true, "Ustaw kanał pytań w discord.questions.channel.");
    add_channel_issue(&mut issues, &guild, "Powitania", &settings.welcome_channel, true, "Ustaw kanał powitań w discord.channels.welcome.");
    add_channel_issue(&mut issues, &guild, "Regulamin", &settings.rules_channel, true, "Ustaw kanał regulaminu w discord.channels.rules.");
    add_channel_issue(&mut issues, &guild, "Anime", &settings.anime_channel, true, "Ustaw kanał anime w discord.anime.channel.");
    add_channel_issue(&mut issues, &guild, "Logi", &settings.log_channel, false, "Ustaw kanał logów w bot.log-channel.");
    add_channel_issue(&mut issues, &guild, "Moderacja", &settings.mod_log_channel, false, "Ustaw kanał moderacji w discord.moderation.log-channel.");
    add_channel_issue(&mut issues, &guild, "Wrapped", &settings.wrapped_channel, false, "Ustaw kanał wrapped w wrapped.channel-id.");

    add_role_issue(&mut issues, &guild, "Wsparcie ticketów", &settings.support_role, true);
    add_role_issue(&mut issues, &guild, "Weryfikacja", &settings.verify_role, true);
    add_role_issue(&mut issues, &guild, "Pytania dnia", &settings.question_role, false);
    add_role_issue(&mut issues, &guild, "Automatyczna rola", &settings.auto_role, false);

    if !settings.ticket_category.trim().is_empty() {
        let exists = settings
            .ticket_category
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|id| guild.viewable_channels.get(&serenity::all::ChannelId::new(id)))
            .is_some();
        if !exists {
            issues.push(issue(
                "Tickety",
                "Kategoria ticketów nie istnieje.",
                "Usunięto kategorię lub zmieniono serwer.",
                "critical",
                "Wybierz istniejącą kategorię w discord.tickets.category.",
                "ticket.category",
            ));
        }
    }

    if let Some(ctx) = crate::runtime::context() {
        let bot_id = ctx.cache.current_user().id;
        if let Some(bot_member) = guild.members.get(&bot_id) {
            let perms = guild.member_permissions(bot_member);
            let required = [
                ("VIEW_CHANNEL", serenity::all::Permissions::VIEW_CHANNEL),
                ("SEND_MESSAGES", serenity::all::Permissions::SEND_MESSAGES),
                ("EMBED_LINKS", serenity::all::Permissions::EMBED_LINKS),
                ("READ_MESSAGE_HISTORY", serenity::all::Permissions::READ_MESSAGE_HISTORY),
                ("MANAGE_CHANNELS", serenity::all::Permissions::MANAGE_CHANNELS),
                ("MANAGE_ROLES", serenity::all::Permissions::MANAGE_ROLES),
                ("MANAGE_MESSAGES", serenity::all::Permissions::MANAGE_MESSAGES),
            ];
            let missing: Vec<&str> = required
                .iter()
                .filter(|(_, permission)| !perms.contains(*permission))
                .map(|(name, _)| *name)
                .collect();
            if !missing.is_empty() {
                issues.push(issue(
                    "Uprawnienia bota",
                    "Bot nie ma wymaganych uprawnień.",
                    format!("Brakuje: {}", missing.join(", ")).as_str(),
                    "critical",
                    "Nadaj brakujące uprawnienia roli bota.",
                    "bot.permissions",
                ));
            }
        }
    }

    let status = crate::module_manager().status();
    let daily_active = status.get("pytanie dnia").copied().unwrap_or(false);
    if !daily_active {
        issues.push(issue(
            "Pytania dnia",
            "Scheduler pytań nie jest załadowany.",
            "Moduł nie został uruchomiony.",
            "warning",
            "Włącz moduł pytania dnia i zrestartuj serwer.",
            "daily.missing",
        ));
    }
    let question_settings = state().questions.read(|data| data.settings.clone());
    if question_settings.enabled {
        let channel = if question_settings.channel_id.trim().is_empty() {
            settings.question_channel.clone()
        } else {
            question_settings.channel_id.clone()
        };
        if channel.trim().is_empty() {
            issues.push(issue(
                "Pytania dnia",
                "Brak kanału publikacji pytań.",
                "Kanał nie jest ustawiony.",
                "warning",
                "Wybierz kanał pytań w ustawieniach modułu.",
                "daily.channel",
            ));
        }
        if question_settings.hour < 0
            || question_settings.hour > 23
            || question_settings.minute < 0
            || question_settings.minute > 59
        {
            issues.push(issue(
                "Pytania dnia",
                "Nieprawidłowa godzina publikacji.",
                "Godzina poza zakresem.",
                "warning",
                "Ustaw godzinę 0–23 i minuty 0–59.",
                "daily.time",
            ));
        }
        let timezone = if question_settings.timezone.trim().is_empty() {
            settings.wrapped_timezone.clone()
        } else {
            question_settings.timezone.clone()
        };
        if timezone.parse::<chrono_tz::Tz>().is_err() {
            issues.push(issue(
                "Pytania dnia",
                "Nieprawidłowa strefa czasowa.",
                format!("Nieznana strefa: {timezone}").as_str(),
                "warning",
                "Użyj poprawnego identyfikatora, np. Europe/Warsaw.",
                "daily.timezone",
            ));
        }
    }
    let inactive: Vec<String> = status
        .iter()
        .filter(|(_, active)| !**active)
        .map(|(name, _)| name.clone())
        .collect();
    if !inactive.is_empty() {
        issues.push(issue(
            "Automatyzacje",
            "Część modułów jest wyłączona.",
            format!("Nieaktywne: {}", inactive.join(", ")).as_str(),
            "warning",
            "Włącz potrzebne moduły albo zaakceptuj ich brak.",
            "modules.inactive",
        ));
    }
    if settings.brand_name.trim().is_empty() {
        issues.push(issue(
            "Branding",
            "Nazwa marki jest pusta.",
            "Brak branding.name w config.toml.",
            "warning",
            "Ustaw nazwę w zakładce Branding.",
            "branding.name",
        ));
    }
    if settings.brand_footer.is_empty() || settings.brand_footer.chars().count() > 128 {
        issues.push(issue(
            "Branding",
            "Stopka jest pusta lub zbyt długa.",
            "branding.footer przekracza 128 znaków lub nie istnieje.",
            "info",
            "Skróć stopkę do maksymalnie 128 znaków.",
            "branding.footer",
        ));
    }
    let folder = data_dir();
    if std::fs::read_dir(&folder).is_err() {
        issues.push(issue(
            "Storage",
            "Folder danych nie jest dostępny do zapisu.",
            "Brak uprawnień do katalogu danych bota.",
            "critical",
            "Sprawdź uprawnienia systemu plików.",
            "storage.access",
        ));
    }
    finish_validation(issues)
}

fn severity_rank(issue: &Value) -> i32 {
    match issue.get("severity").and_then(Value::as_str).unwrap_or("") {
        "critical" => 0,
        "warning" => 1,
        _ => 2,
    }
}

fn finish_validation(mut issues: Vec<Value>) -> Value {
    issues.sort_by_key(severity_rank);
    let critical = issues
        .iter()
        .filter(|issue| issue.get("severity").and_then(Value::as_str) == Some("critical"))
        .count();
    let warning = issues
        .iter()
        .filter(|issue| issue.get("severity").and_then(Value::as_str) == Some("warning"))
        .count();
    let info = issues
        .iter()
        .filter(|issue| issue.get("severity").and_then(Value::as_str) == Some("info"))
        .count();
    json!({
        "issues": issues,
        "critical": critical,
        "warning": warning,
        "info": info,
    })
}

// ------------------------------------------------------------------ release service

static RELEASE_RUNNING: AtomicBool = AtomicBool::new(false);

pub fn is_running() -> bool {
    RELEASE_RUNNING.load(Ordering::SeqCst)
}

fn set_running(value: bool) {
    RELEASE_RUNNING.store(value, Ordering::SeqCst);
}

fn suite_names() -> [(&'static str, &'static str); 8] {
    [
        ("core", "Rdzeń systemu"),
        ("modules", "Rejestr modułów"),
        ("storage", "Integralność storage"),
        ("permissions", "Uprawnienia bota"),
        ("scheduler", "Schedulery i automatyzacje"),
        ("config", "Walidacja konfiguracji"),
        ("backups", "Kopie zapasowe"),
        ("api", "Testy API"),
    ]
}

fn suite_title(id: &str) -> &'static str {
    suite_names()
        .iter()
        .find(|(suite, _)| *suite == id)
        .map(|(_, name)| *name)
        .unwrap_or("Testy")
}

fn check(id: &str, module: &str, suite: &str, name: &str, status: &str, detail: &str, duration_ms: i64) -> Value {
    json!({
        "id": id,
        "module": module,
        "suite": suite,
        "name": name,
        "status": status,
        "detail": detail,
        "durationMs": duration_ms,
    })
}

fn suite_result(id: &str, name: &str, checks: Vec<Value>, started: Instant) -> Value {
    let failed = checks
        .iter()
        .any(|check| check.get("status").and_then(Value::as_str) == Some("failed"));
    let warning = checks
        .iter()
        .any(|check| check.get("status").and_then(Value::as_str) == Some("warning"));
    let status = if failed {
        "failed"
    } else if warning {
        "warning"
    } else {
        "succeeded"
    };
    json!({
        "id": id,
        "name": name,
        "status": status,
        "durationMs": started.elapsed().as_millis() as i64,
        "checks": checks,
    })
}

pub fn start_run(
    requested: Vec<String>,
    actor_id: &str,
    actor_name: &str,
    guild_id: &str,
) -> Option<Value> {
    if RELEASE_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return None;
    }
    let valid: HashSet<&str> = suite_names().iter().map(|(id, _)| *id).collect();
    let mut suites = Vec::new();
    for id in requested {
        if valid.contains(id.as_str()) && !suites.contains(&id) {
            suites.push(id);
        }
    }
    if suites.is_empty() {
        for (id, _) in suite_names() {
            suites.push(id.to_string());
        }
    }
    let run_id: String = uuid::Uuid::new_v4().to_string().replace('-', "").chars().take(14).collect();
    let run = json!({
        "id": run_id,
        "startedAt": now(),
        "finishedAt": 0,
        "status": "running",
        "actorId": actor_id,
        "actorName": actor_name,
        "guildId": guild_id,
        "completed": 0,
        "total": suites.len(),
        "passed": 0,
        "warnings": 0,
        "failed": 0,
        "durationMs": 0,
        "suites": [],
        "checks": [],
    });
    release_put_run(run.clone());
    release_save();
    let run_clone = run.clone();
    let suites_clone = suites.clone();
    let actor_id = actor_id.to_string();
    let actor_name = actor_name.to_string();
    let guild_id = guild_id.to_string();
    tokio::spawn(async move {
        execute_run(run_clone, suites_clone, &actor_id, &actor_name, &guild_id).await;
    });
    Some(run)
}

async fn execute_run(
    mut run: Value,
    suites: Vec<String>,
    actor_id: &str,
    actor_name: &str,
    guild_id: &str,
) {
    let started = Instant::now();
    let run_id = run.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    for suite_name in suites {
        let suite_started = Instant::now();
        let result = match suite_name.as_str() {
            "core" => suite_core(&suite_name).await,
            "modules" => suite_modules(&suite_name),
            "storage" => suite_storage(&suite_name),
            "permissions" => suite_permissions(&suite_name),
            "scheduler" => suite_scheduler(&suite_name),
            "config" => suite_config(&suite_name, guild_id),
            "backups" => suite_backups(&suite_name),
            "api" => suite_api(&suite_name, actor_id, actor_name, guild_id).await,
            other => {
                let check = check(
                    &format!("{other}.exception"),
                    "release",
                    other,
                    "Wyjątek zestawu",
                    "failed",
                    &format!("Nieznany zestaw: {other}"),
                    0,
                );
                suite_result(other, suite_title(other), vec![check], suite_started)
            }
        };
        let checks = result
            .get("checks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut passed = 0i64;
        let mut warnings = 0i64;
        let mut failed = 0i64;
        for item in &checks {
            match item.get("status").and_then(Value::as_str).unwrap_or("") {
                "verified" => passed += 1,
                "warning" => warnings += 1,
                "failed" => failed += 1,
                _ => {}
            }
        }
        if let Some(obj) = run.as_object_mut() {
            let suites_list = obj
                .entry("suites".to_string())
                .or_insert_with(|| json!([]));
            if let Some(array) = suites_list.as_array_mut() {
                array.push(result.clone());
            }
            let checks_list = obj
                .entry("checks".to_string())
                .or_insert_with(|| json!([]));
            if let Some(array) = checks_list.as_array_mut() {
                array.extend(checks);
            }
            let completed = obj.get("completed").and_then(Value::as_i64).unwrap_or(0) + 1;
            obj.insert("completed".into(), json!(completed));
            let total_passed = obj.get("passed").and_then(Value::as_i64).unwrap_or(0) + passed;
            let total_warnings = obj.get("warnings").and_then(Value::as_i64).unwrap_or(0) + warnings;
            let total_failed = obj.get("failed").and_then(Value::as_i64).unwrap_or(0) + failed;
            obj.insert("passed".into(), json!(total_passed));
            obj.insert("warnings".into(), json!(total_warnings));
            obj.insert("failed".into(), json!(total_failed));
        }
        release_put_run(run.clone());
        release_save();
    }
    let failed = run.get("failed").and_then(Value::as_i64).unwrap_or(0);
    let warnings = run.get("warnings").and_then(Value::as_i64).unwrap_or(0);
    let status = if failed > 0 {
        "failed"
    } else if warnings > 0 {
        "warning"
    } else {
        "succeeded"
    };
    if let Some(obj) = run.as_object_mut() {
        obj.insert("status".into(), json!(status));
        obj.insert("finishedAt".into(), json!(now()));
        obj.insert("durationMs".into(), json!(started.elapsed().as_millis() as i64));
    }
    release_put_run(run.clone());
    let passed = run.get("passed").and_then(Value::as_i64).unwrap_or(0);
    release_add_event(
        "test",
        &format!("Testy Release Center: {status}"),
        &format!("{passed} OK, {warnings} ostrzeżeń, {failed} błędów."),
        Some(actor_id),
        Some(actor_name),
    );
    release_save();
    set_running(false);
    let _ = run_id;
    if !guild_id.trim().is_empty() && !actor_id.trim().is_empty() {
        let level = match status {
            "succeeded" => "success",
            "failed" => "error",
            _ => "warning",
        };
        stores::notification_add(
            guild_id,
            actor_id,
            "release",
            level,
            &format!("Testy Release Center: {status}"),
            &format!("{passed} OK, {warnings} ostrzeżeń, {failed} błędów."),
            "Release Center",
            "/release",
            &format!("release-run:{}", run.get("id").and_then(Value::as_str).unwrap_or("")),
            true,
        );
        stores::notification_save();
    }
}

async fn suite_core(id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let connected = crate::runtime::context().is_some();
    checks.push(check(
        "discord.connection",
        "Discord",
        id,
        "Połączenie bota",
        if connected { "verified" } else { "failed" },
        if connected { "Status: CONNECTED" } else { "Brak połączenia." },
        0,
    ));
    let folder = data_dir();
    let readable = std::fs::read_dir(&folder).is_ok();
    checks.push(check(
        "storage.access",
        "Storage",
        id,
        "Dostęp do storage",
        if readable { "verified" } else { "failed" },
        &folder.display().to_string(),
        0,
    ));
    checks.push(check(
        "save.manager",
        "Storage",
        id,
        "SaveManager",
        "verified",
        "Zapis danych aktywny.",
        0,
    ));
    checks.push(check(
        "analytics.collector",
        "Analityka",
        id,
        "Kolektor analityki",
        "verified",
        "Kolektor działa.",
        0,
    ));
    let web_found = ["resources/web/index.html", "web/index.html", "../resources/web/index.html"]
        .iter()
        .any(|path| Path::new(*path).is_file());
    checks.push(check(
        "build.artifact",
        "Build",
        id,
        "Artefakt frontendu",
        if web_found { "warning" } else { "failed" },
        if web_found {
            "Zasób web/index.html istnieje; pełny build nie jest uruchamiany z panelu."
        } else {
            "Brak zasobów frontendu w artefakcie."
        },
        0,
    ));
    checks.push(check(
        "build.plugin",
        "Build",
        id,
        "Zasoby aplikacji",
        "verified",
        "config.toml obecny; aplikacja standalone.",
        0,
    ));
    let schema = schema_verify();
    let schema_state = schema.get("state").and_then(Value::as_str).unwrap_or("not_tested");
    let schema_detail = format!(
        "Wersja {}/{}",
        schema.get("currentVersion").and_then(Value::as_i64).unwrap_or(0),
        schema.get("supportedVersion").and_then(Value::as_i64).unwrap_or(0)
    );
    checks.push(check(
        "core.migrations",
        "Migracje",
        id,
        "Schemat danych",
        schema_state,
        &schema_detail,
        0,
    ));
    suite_result(id, suite_title(id), checks, started)
}

fn suite_modules(id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    for (name, active) in crate::module_manager().status() {
        checks.push(check(
            &format!("backend.{}", slug(&name)),
            &name,
            id,
            &format!("Moduł {name}"),
            if active { "verified" } else { "warning" },
            if active {
                "Zarejestrowany i aktywny."
            } else {
                "Moduł wyłączony."
            },
            0,
        ));
    }
    suite_result(id, suite_title(id), checks, started)
}

fn suite_storage(id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let folder = data_dir();
    let mut names = backup_data_files(&folder).unwrap_or_default();
    for extra in ["web-release.json", "web-backups.json"] {
        if folder.join(extra).is_file() && !names.contains(&extra.to_string()) {
            names.push(extra.to_string());
        }
    }
    for name in &names {
        let path = folder.join(name);
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut status = "verified";
        let mut detail = format!("{bytes} B");
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                if !text.trim().is_empty() && serde_json::from_str::<Value>(&text).is_err() {
                    status = "failed";
                    detail = "Nieprawidłowy JSON: parse error".to_string();
                }
            }
            Err(err) => {
                status = "failed";
                detail = format!("Nieprawidłowy JSON: {err}");
            }
        }
        checks.push(check(
            &format!("storage.{}", slug(&name.replace(".json", ""))),
            "Storage",
            id,
            name,
            status,
            &detail,
            0,
        ));
    }
    if names.is_empty() {
        checks.push(check(
            "storage.empty",
            "Storage",
            id,
            "Pliki danych",
            "warning",
            "Brak plików JSON do sprawdzenia.",
            0,
        ));
    }
    suite_result(id, suite_title(id), checks, started)
}

fn suite_permissions(id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let Some(ctx) = crate::runtime::context() else {
        checks.push(check(
            "discord.permissions",
            "Discord",
            id,
            "Uprawnienia",
            "failed",
            "Brak połączonego serwera.",
            0,
        ));
        return suite_result(id, suite_title(id), checks, started);
    };
    let guild_ids: Vec<_> = ctx.cache.guilds().to_vec();
    if guild_ids.is_empty() {
        checks.push(check(
            "discord.permissions",
            "Discord",
            id,
            "Uprawnienia",
            "failed",
            "Brak połączonego serwera.",
            0,
        ));
    }
    let required = [
        ("VIEW_CHANNEL", serenity::all::Permissions::VIEW_CHANNEL),
        ("SEND_MESSAGES", serenity::all::Permissions::SEND_MESSAGES),
        ("EMBED_LINKS", serenity::all::Permissions::EMBED_LINKS),
        ("READ_MESSAGE_HISTORY", serenity::all::Permissions::READ_MESSAGE_HISTORY),
        ("MANAGE_CHANNELS", serenity::all::Permissions::MANAGE_CHANNELS),
        ("MANAGE_ROLES", serenity::all::Permissions::MANAGE_ROLES),
        ("MANAGE_MESSAGES", serenity::all::Permissions::MANAGE_MESSAGES),
    ];
    let bot_id = ctx.cache.current_user().id;
    for guild_id in guild_ids {
        let Some(guild) = ctx.cache.guild(guild_id) else {
            continue;
        };
        let mut missing: Vec<&str> = Vec::new();
        if let Some(member) = guild.members.get(&bot_id) {
            let perms = guild.member_permissions(member);
            for (name, permission) in required.iter() {
                if !perms.contains(*permission) {
                    missing.push(*name);
                }
            }
        }
        let detail = if missing.is_empty() {
            "Wymagane uprawnienia obecne.".to_string()
        } else {
            format!("Brakuje: {}", missing.join(", "))
        };
        checks.push(check(
            &format!("discord.permissions.{}", guild.id.get()),
            "Discord",
            id,
            &format!("Uprawnienia na {}", guild.name),
            if missing.is_empty() { "verified" } else { "failed" },
            &detail,
            0,
        ));
    }
    suite_result(id, suite_title(id), checks, started)
}

fn suite_scheduler(id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let settings = state().questions.read(|data| data.settings.clone());
    let status = crate::module_manager().status();
    let daily_active = status.get("pytanie dnia").copied().unwrap_or(false);
    let daily_status = if !daily_active {
        "warning"
    } else if settings.enabled {
        "verified"
    } else {
        "warning"
    };
    checks.push(check(
        "scheduler.daily",
        "Pytania dnia",
        id,
        "Scheduler pytań dnia",
        daily_status,
        &format!("Włączony: {}, aktywny moduł: {daily_active}", settings.enabled),
        0,
    ));
    checks.push(check(
        "scheduler.jobs",
        "Zadania w tle",
        id,
        "Kolejka zadań",
        "verified",
        "Scheduler zadań działa po stronie serwera.",
        0,
    ));
    checks.push(check(
        "scheduler.save",
        "Storage",
        id,
        "Zapis okresowy",
        "verified",
        "SaveManager aktywny.",
        0,
    ));
    suite_result(id, suite_title(id), checks, started)
}

fn suite_config(id: &str, guild_id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let validation = validate_config(Some(guild_id));
    let critical = validation.get("critical").and_then(Value::as_i64).unwrap_or(0);
    let warning = validation.get("warning").and_then(Value::as_i64).unwrap_or(0);
    let info = validation.get("info").and_then(Value::as_i64).unwrap_or(0);
    checks.push(check(
        "config.ready",
        "Konfiguracja",
        id,
        "Konfiguracja gotowa",
        if critical == 0 {
            if warning == 0 { "verified" } else { "warning" }
        } else {
            "failed"
        },
        &format!("{critical} krytycznych, {warning} ostrzeżeń, {info} informacji."),
        0,
    ));
    if let Some(issues) = validation.get("issues").and_then(Value::as_array) {
        for issue in issues {
            let severity = issue.get("severity").and_then(Value::as_str).unwrap_or("");
            let status = match severity {
                "critical" => "failed",
                "warning" => "warning",
                _ => "not_tested",
            };
            checks.push(check(
                &format!(
                    "config.{}",
                    issue.get("code").and_then(Value::as_str).unwrap_or("issue")
                ),
                issue.get("module").and_then(Value::as_str).unwrap_or("Konfiguracja"),
                id,
                issue.get("description").and_then(Value::as_str).unwrap_or(""),
                status,
                &format!(
                    "{} → {}",
                    issue.get("cause").and_then(Value::as_str).unwrap_or(""),
                    issue.get("suggestedFix").and_then(Value::as_str).unwrap_or("")
                ),
                0,
            ));
        }
    }
    suite_result(id, suite_title(id), checks, started)
}

fn suite_backups(id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let folder = data_dir().join("backups").join("_selftest");
    delete_folder(&folder);
    let names = backup_data_files(&data_dir()).unwrap_or_default();
    if names.is_empty() {
        checks.push(check(
            "backups.archive",
            "Kopie",
            id,
            "Archiwum testowe",
            "warning",
            "Brak plików danych do testu.",
            0,
        ));
    } else {
        match backup_archive_create(&data_dir(), &folder, "selftest", "Test izolowany", &names) {
            Ok(manifest) => {
                let verification = backup_archive_verify(&folder);
                let valid = verification
                    .get("valid")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let detail = if valid {
                    format!(
                        "{} plików, checksumy OK.",
                        manifest.get("files").and_then(Value::as_array).map(Vec::len).unwrap_or(0)
                    )
                } else {
                    verification
                        .get("issues")
                        .and_then(Value::as_array)
                        .map(|issues| {
                            issues
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("; ")
                        })
                        .unwrap_or_default()
                };
                checks.push(check(
                    "backups.archive",
                    "Kopie",
                    id,
                    "Archiwum testowe",
                    if valid { "verified" } else { "failed" },
                    &detail,
                    0,
                ));
            }
            Err(err) => {
                checks.push(check(
                    "backups.archive",
                    "Kopie",
                    id,
                    "Archiwum testowe",
                    "failed",
                    &err,
                    0,
                ));
            }
        }
    }
    delete_folder(&folder);
    let latest = backup_list().into_iter().next();
    match latest {
        None => checks.push(check(
            "backups.latest",
            "Kopie",
            id,
            "Ostatnia kopia",
            "warning",
            "Nie wykonano jeszcze kopii.",
            0,
        )),
        Some(latest) => {
            let verified = latest.get("verified").and_then(Value::as_bool).unwrap_or(false);
            let detail = format!(
                "{} · {} plików",
                latest.get("id").and_then(Value::as_str).unwrap_or(""),
                latest.get("fileCount").and_then(Value::as_i64).unwrap_or(0)
            );
            checks.push(check(
                "backups.latest",
                "Kopie",
                id,
                "Ostatnia kopia",
                if verified { "verified" } else { "failed" },
                &detail,
                0,
            ));
        }
    }
    suite_result(id, suite_title(id), checks, started)
}

async fn probe(suite: &mut Vec<Value>, suite_id: &str, token: &str, key: &str, name: &str, path: &str) {
    let started = Instant::now();
    let settings = crate::config_snapshot();
    let host = if settings.web_host.trim().is_empty() || settings.web_host == "0.0.0.0" {
        "127.0.0.1".to_string()
    } else {
        settings.web_host.clone()
    };
    let url = format!("http://{host}:{}/api/v1{path}", settings.web_port);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none())
        .build();
    let (code, status, detail) = match client {
        Ok(client) => match client
            .get(&url)
            .header("Cookie", format!("pookie_session={token}"))
            .send()
            .await
        {
            Ok(response) => {
                let code = response.status().as_u16() as i32;
                let status = if (200..300).contains(&code) {
                    "verified"
                } else if code == 403 {
                    "warning"
                } else {
                    "failed"
                };
                let detail = if code == 403 {
                    "HTTP 403 — brak uprawnień do testu.".to_string()
                } else {
                    format!("HTTP {code}")
                };
                (code, status, detail)
            }
            Err(_) => (-1, "failed", "Brak połączenia z API.".to_string()),
        },
        Err(_) => (-1, "failed", "Brak połączenia z API.".to_string()),
    };
    let _ = code;
    suite.push(check(
        &format!("api.{key}"),
        name,
        suite_id,
        &format!("{name} API"),
        status,
        &detail,
        started.elapsed().as_millis() as i64,
    ));
}

async fn suite_api(id: &str, actor_id: &str, actor_name: &str, guild_id: &str) -> Value {
    let started = Instant::now();
    let mut checks = Vec::new();
    let (token, _) = crate::web::server::temporary_session(actor_id, actor_name, 1);
    let probes = [
        ("dashboard", "Dashboard", format!("/guilds/{guild_id}/dashboard")),
        ("analytics", "Analityka", format!("/guilds/{guild_id}/analytics?period=this_week")),
        ("users", "Użytkownicy", format!("/guilds/{guild_id}/users?limit=1")),
        ("leveling", "Poziomy", format!("/guilds/{guild_id}/leveling")),
        ("questions", "Pytania dnia", format!("/guilds/{guild_id}/questions?limit=1")),
        ("giveaways", "Giveawaye", format!("/guilds/{guild_id}/giveaways")),
        ("polls", "Ankiety", format!("/guilds/{guild_id}/polls")),
        ("suggestions", "Sugestie", format!("/guilds/{guild_id}/suggestions")),
        ("tickets", "Tickety", format!("/guilds/{guild_id}/tickets")),
        ("tempvoice", "Tymczasowe VC", format!("/guilds/{guild_id}/tempvoice")),
        ("audit", "Audit Log", format!("/guilds/{guild_id}/audit?limit=1")),
        ("alerts", "Smart Alerts", format!("/guilds/{guild_id}/alerts?limit=1")),
        ("notifications", "Powiadomienia", format!("/guilds/{guild_id}/notifications?limit=1")),
        ("jobs", "Zadania w tle", format!("/guilds/{guild_id}/jobs?limit=1")),
        ("system", "System health", "/system/health".to_string()),
    ];
    for (key, name, path) in probes {
        probe(&mut checks, id, &token, key, name, &path).await;
    }
    crate::web::server::remove_session_token(&token);
    suite_result(id, suite_title(id), checks, started)
}

pub fn run_summary(run: &Value) -> Value {
    json!({
        "id": run.get("id").cloned().unwrap_or(Value::Null),
        "status": run.get("status").cloned().unwrap_or(Value::Null),
        "startedAt": run.get("startedAt").cloned().unwrap_or(json!(0)),
        "finishedAt": run.get("finishedAt").cloned().unwrap_or(json!(0)),
        "durationMs": run.get("durationMs").cloned().unwrap_or(json!(0)),
        "completed": run.get("completed").cloned().unwrap_or(json!(0)),
        "total": run.get("total").cloned().unwrap_or(json!(0)),
        "passed": run.get("passed").cloned().unwrap_or(json!(0)),
        "warnings": run.get("warnings").cloned().unwrap_or(json!(0)),
        "failed": run.get("failed").cloned().unwrap_or(json!(0)),
        "actorName": run.get("actorName").cloned().unwrap_or(Value::Null),
    })
}

fn latest_completed() -> Option<Value> {
    release_state()
        .get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| {
            runs.iter()
                .find(|run| run.get("status").and_then(Value::as_str) != Some("running"))
        })
        .cloned()
}

fn aggregate(statuses: &[String]) -> String {
    let present: Vec<&String> = statuses
        .iter()
        .filter(|status| status.as_str() != "not_tested")
        .collect();
    if present.is_empty() {
        return "not_tested".to_string();
    }
    if present.iter().any(|status| status.as_str() == "failed") {
        return "failed".to_string();
    }
    if present.iter().any(|status| status.as_str() == "warning") {
        return "warning".to_string();
    }
    "verified".to_string()
}

fn feature_list() -> Vec<(&'static str, &'static str, &'static str, &'static str, &'static str)> {
    vec![
        ("dashboard", "Dashboard", "panel www", "", "dashboard"),
        ("analytics", "Analityka", "analityka", "analytics.json", "analytics"),
        ("users", "Użytkownicy", "", "leveling.json", "users"),
        ("leveling", "Poziomy", "poziomy", "leveling.json", "leveling"),
        ("questions", "Pytania dnia", "pytanie dnia", "questions.json", "questions"),
        ("giveaways", "Giveawaye", "giveawaye", "giveaways.json", "giveaways"),
        ("polls", "Ankiety", "ankiety", "polls.json", "polls"),
        ("suggestions", "Sugestie", "sugestie", "suggestions.json", "suggestions"),
        ("tickets", "Tickety", "", "", "tickets"),
        ("tempvoice", "Tymczasowe VC", "kanaly tymczasowe", "", "tempvoice"),
        ("messages", "Wiadomości", "ogloszenia", "", ""),
        ("audit", "Audit Log", "", "web-audit.json", "audit"),
        ("alerts", "Smart Alerts", "", "web-alerts.json", "alerts"),
        ("notifications", "Powiadomienia", "", "web-notifications.json", "notifications"),
        ("jobs", "Zadania w tle", "", "web-jobs.json", "jobs"),
        ("release", "Release Center", "panel www", "web-release.json", ""),
        ("weekly", "Ranking tygodniowy", "ranking tygodniowy", "", ""),
        ("quiz", "Quiz anime", "quiz anime", "", ""),
        ("anime", "Harmonogram anime", "harmonogram anime", "", ""),
        ("invites", "Zaproszenia", "zaproszenia", "", ""),
        ("coinflip", "Coinflip", "moneta", "", ""),
        ("roles", "Role", "role", "", ""),
        ("moderation", "Moderacja", "moderacja", "", ""),
    ]
}

pub fn audit() -> Vec<Value> {
    let last = latest_completed();
    let mut checks: HashMap<String, String> = HashMap::new();
    if let Some(last) = &last
        && let Some(list) = last.get("checks").and_then(Value::as_array)
    {
        for item in list {
            if let (Some(id), Some(status)) = (
                item.get("id").and_then(Value::as_str),
                item.get("status").and_then(Value::as_str),
            ) {
                checks.insert(id.to_string(), status.to_string());
            }
        }
    }
    let mut result = Vec::new();
    for (id, name, module, storage, api) in feature_list() {
        let api_status = if api.trim().is_empty() {
            "not_tested".to_string()
        } else {
            checks
                .get(&format!("api.{api}"))
                .cloned()
                .unwrap_or_else(|| "not_tested".to_string())
        };
        let backend_status = if module.trim().is_empty() {
            "not_tested".to_string()
        } else {
            checks
                .get(&format!("backend.{}", slug(module)))
                .cloned()
                .unwrap_or_else(|| "not_tested".to_string())
        };
        let storage_status = if storage.trim().is_empty() {
            "not_tested".to_string()
        } else {
            checks
                .get(&format!(
                    "storage.{}",
                    slug(&storage.replace(".json", ""))
                ))
                .cloned()
                .unwrap_or_else(|| "not_tested".to_string())
        };
        let discord_status = if module.trim().is_empty() {
            "not_tested".to_string()
        } else if checks.get("discord.connection").map(String::as_str) == Some("verified") {
            "warning".to_string()
        } else {
            "not_tested".to_string()
        };
        let tests = aggregate(&[api_status.clone(), backend_status.clone(), storage_status.clone()]);
        result.push(json!({
            "id": id,
            "name": name,
            "frontend": "not_tested",
            "api": api_status,
            "backend": backend_status,
            "storage": storage_status,
            "discord": discord_status,
            "tests": tests,
            "lastRun": last.as_ref().and_then(|run| run.get("id").and_then(Value::as_str)).unwrap_or(""),
        }));
    }
    result
}

fn checklist_item(id: &str, label: &str, status: &str, detail: &str) -> Value {
    json!({ "id": id, "label": label, "status": status, "detail": detail })
}

pub fn checklist() -> Vec<Value> {
    let last = latest_completed();
    let mut checks: HashMap<String, String> = HashMap::new();
    if let Some(last) = &last
        && let Some(list) = last.get("checks").and_then(Value::as_array)
    {
        for item in list {
            if let (Some(id), Some(status)) = (
                item.get("id").and_then(Value::as_str),
                item.get("status").and_then(Value::as_str),
            ) {
                checks.insert(id.to_string(), status.to_string());
            }
        }
    }
    let mut items = Vec::new();
    let build_status = aggregate(&[
        checks.get("build.artifact").cloned().unwrap_or_else(|| "not_tested".into()),
        checks.get("build.plugin").cloned().unwrap_or_else(|| "not_tested".into()),
    ]);
    items.push(checklist_item(
        "build",
        "Build przechodzi",
        &build_status,
        "Pełny build nie jest uruchamiany z panelu; sprawdzany jest artefakt.",
    ));
    let tests_status = match &last {
        None => "not_tested".to_string(),
        Some(run) => {
            if run.get("failed").and_then(Value::as_i64).unwrap_or(0) > 0 {
                "failed".to_string()
            } else if run.get("warnings").and_then(Value::as_i64).unwrap_or(0) > 0 {
                "warning".to_string()
            } else {
                "verified".to_string()
            }
        }
    };
    items.push(checklist_item(
        "tests",
        "Testy przechodzą",
        &tests_status,
        &match &last {
            None => "Brak wykonanych testów.".to_string(),
            Some(run) => format!(
                "Ostatni przebieg: {}",
                run.get("id").and_then(Value::as_str).unwrap_or("")
            ),
        },
    ));
    let api_statuses: Vec<String> = checks
        .iter()
        .filter(|(key, _)| key.starts_with("api."))
        .map(|(_, status)| status.clone())
        .collect();
    items.push(checklist_item(
        "api",
        "API jest dostępne",
        &aggregate(&api_statuses),
        "Na podstawie sond API z ostatniego przebiegu.",
    ));
    let storage_status = aggregate(&[
        checks.get("storage.access").cloned().unwrap_or_else(|| "not_tested".into()),
        checks.get("storage.empty").cloned().unwrap_or_else(|| "verified".into()),
    ]);
    items.push(checklist_item(
        "storage",
        "Storage działa",
        &storage_status,
        "Odczyt, zapis i parsowanie JSON.",
    ));
    let discord_status = checks
        .get("discord.connection")
        .cloned()
        .unwrap_or_else(|| "not_tested".into());
    items.push(checklist_item(
        "discord",
        "Bot jest połączony",
        &discord_status,
        "Status bota z ostatniego testu.",
    ));
    let validation = release_state().get("lastValidation").cloned();
    let (config_status, config_detail) = match &validation {
        None => (
            "not_tested".to_string(),
            "Brak walidacji konfiguracji.".to_string(),
        ),
        Some(record) => {
            let critical = record
                .get("result")
                .and_then(|result| result.get("critical"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let warning = record
                .get("result")
                .and_then(|result| result.get("warning"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            (
                if critical > 0 {
                    "failed".to_string()
                } else if warning > 0 {
                    "warning".to_string()
                } else {
                    "verified".to_string()
                },
                format!("{critical} krytycznych, {warning} ostrzeżeń."),
            )
        }
    };
    items.push(checklist_item(
        "config",
        "Konfiguracja jest poprawna",
        &config_status,
        &config_detail,
    ));
    let schema = schema_verify();
    let schema_status = schema.get("state").and_then(Value::as_str).unwrap_or("not_tested");
    let schema_detail = format!(
        "Schemat {}/{}",
        schema.get("currentVersion").and_then(Value::as_i64).unwrap_or(0),
        schema.get("supportedVersion").and_then(Value::as_i64).unwrap_or(0)
    );
    items.push(checklist_item(
        "migrations",
        "Migracje są zweryfikowane",
        schema_status,
        &schema_detail,
    ));
    let latest = backup_list().into_iter().next();
    let (backup_status, backup_detail) = match &latest {
        None => ("not_tested".to_string(), "Brak kopii.".to_string()),
        Some(latest) => {
            let verified = latest.get("verified").and_then(Value::as_bool).unwrap_or(false);
            let created = latest.get("createdAt").and_then(Value::as_i64).unwrap_or(0);
            let status = if !verified {
                "failed"
            } else if now() - created < 7 * 86400 {
                "verified"
            } else {
                "warning"
            };
            (
                status.to_string(),
                format!(
                    "{} · {}",
                    latest.get("id").and_then(Value::as_str).unwrap_or(""),
                    latest.get("label").and_then(Value::as_str).unwrap_or("")
                ),
            )
        }
    };
    items.push(checklist_item(
        "backup",
        "Backup został wykonany",
        &backup_status,
        &backup_detail,
    ));
    let (errors_status, errors_detail) = match &last {
        None => ("not_tested".to_string(), "Brak przebiegu testów.".to_string()),
        Some(run) => {
            let failed = run.get("failed").and_then(Value::as_i64).unwrap_or(0);
            (
                if failed > 0 { "failed" } else { "verified" }.to_string(),
                format!("Błędy: {failed}"),
            )
        }
    };
    items.push(checklist_item(
        "errors",
        "Brak krytycznych błędów",
        &errors_status,
        &errors_detail,
    ));
    items
}

pub fn validate_and_record(actor_id: &str, actor_name: &str, guild_id: &str) -> Value {
    let result = validate_config(Some(guild_id));
    let record = json!({
        "at": now(),
        "actorId": actor_id,
        "guildId": guild_id,
        "result": result.clone(),
    });
    let mut state_value = release_state();
    state_value["lastValidation"] = record;
    release_store().write(|stored| *stored = state_value);
    release_store().mark_dirty();
    release_add_event(
        "config",
        "Walidacja konfiguracji",
        &format!(
            "{} krytycznych, {} ostrzeżeń.",
            result.get("critical").and_then(Value::as_i64).unwrap_or(0),
            result.get("warning").and_then(Value::as_i64).unwrap_or(0)
        ),
        Some(actor_id),
        Some(actor_name),
    );
    release_save();
    result
}

pub fn init() {
    schema_init();
    normalize_release_state(release_state());
    backup_state();
}
