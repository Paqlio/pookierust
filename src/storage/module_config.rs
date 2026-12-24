//! Włączanie/wyłączanie modułów bota z dashboardu (Module Health Center).
//! Przechowywane w `module-config.json`.

use serde_json::{Value, json};

use crate::state::{state, try_state};

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

pub fn is_enabled(name: &str) -> bool {
    let Some(state) = try_state() else {
        return true;
    };
    state.module_config.read(|root| {
        root.get("modules")
            .and_then(|modules| modules.get(name))
            .and_then(|entry| entry.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true)
    })
}

pub fn entry(name: &str) -> Value {
    let Some(state) = try_state() else {
        return json!({ "enabled": true });
    };
    state.module_config.read(|root| {
        root.get("modules")
            .and_then(|modules| modules.get(name))
            .cloned()
            .unwrap_or_else(|| json!({ "enabled": true }))
    })
}

pub fn disabled_modules() -> Vec<String> {
    let Some(state) = try_state() else {
        return Vec::new();
    };
    state.module_config.read(|root| {
        root.get("modules")
            .and_then(Value::as_object)
            .map(|modules| {
                modules
                    .iter()
                    .filter(|(_, entry)| {
                        entry.get("enabled").and_then(Value::as_bool) == Some(false)
                    })
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default()
    })
}

pub fn set_enabled(name: &str, enabled: bool, actor: &str) -> bool {
    let state = state();
    let name = name.to_string();
    let actor = actor.to_string();
    let changed = state.module_config.write(|root| {
        if !root.is_object() {
            *root = json!({ "modules": {} });
        }
        let modules = root
            .as_object_mut()
            .expect("object")
            .entry("modules".to_string())
            .or_insert_with(|| json!({}));
        if !modules.is_object() {
            *modules = json!({});
        }
        let previous = modules
            .get(&name)
            .and_then(|entry| entry.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        modules.as_object_mut().expect("object").insert(
            name,
            json!({
                "enabled": enabled,
                "updatedAt": now_epoch(),
                "updatedBy": actor,
            }),
        );
        previous != enabled
    });
    if changed {
        state.module_config.save();
    }
    changed
}
