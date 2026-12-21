use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use futures::FutureExt;
use serde::Serialize;

use crate::core::{BotModule, ModuleRegistration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ModuleState {
    Healthy,
    Degraded,
    Failed,
    Stoppable,
    Stopped,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleHealth {
    pub name: String,
    pub state: ModuleState,
    pub started_at: i64,
    pub stopped_at: i64,
    pub last_error: String,
    pub error_count: i64,
    pub startup_millis: u64,
    pub dependencies: Vec<String>,
    pub restartable: bool,
}

struct Entry {
    module: Arc<dyn BotModule>,
    name: String,
    dependencies: Vec<String>,
    state: ModuleState,
    started_at: i64,
    stopped_at: i64,
    last_error: String,
    error_count: i64,
    startup_millis: u64,
    restartable: bool,
}

pub struct ModuleManager {
    entries: Mutex<Vec<Entry>>,
}

fn epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl ModuleManager {
    pub fn new() -> Self {
        let entries = inventory::iter::<ModuleRegistration>
            .into_iter()
            .map(|registration| {
                let module: Arc<dyn BotModule> = Arc::from((registration.create)());
                Entry {
                    name: module.name().to_string(),
                    dependencies: module
                        .dependencies()
                        .iter()
                        .map(|d| d.to_string())
                        .collect(),
                    state: ModuleState::Stopped,
                    started_at: 0,
                    stopped_at: 0,
                    last_error: String::new(),
                    error_count: 0,
                    startup_millis: 0,
                    restartable: module.restartable(),
                    module,
                }
            })
            .collect();
        Self {
            entries: Mutex::new(entries),
        }
    }

    fn ordered_indices(entries: &[Entry]) -> Vec<usize> {
        let by_name: HashMap<&str, usize> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.as_str(), i))
            .collect();
        let mut indegree = vec![0usize; entries.len()];
        let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
        let mut available = vec![false; entries.len()];
        for (i, entry) in entries.iter().enumerate() {
            if entry
                .dependencies
                .iter()
                .any(|d| !by_name.contains_key(d.as_str()))
            {
                continue;
            }
            available[i] = true;
            for dep in &entry.dependencies {
                if let Some(&dep_index) = by_name.get(dep.as_str()) {
                    dependents[dep_index].push(i);
                    indegree[i] += 1;
                }
            }
        }
        let mut queue: Vec<usize> = (0..entries.len())
            .filter(|&i| available[i] && indegree[i] == 0)
            .collect();
        let mut result = Vec::new();
        let mut head = 0;
        while head < queue.len() {
            let index = queue[head];
            head += 1;
            result.push(index);
            for &dependent in &dependents[index] {
                indegree[dependent] -= 1;
                if indegree[dependent] == 0 {
                    queue.push(dependent);
                }
            }
        }
        result
    }

    fn ordered_names(&self, reverse: bool) -> Vec<String> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut names: Vec<String> = Self::ordered_indices(&entries)
            .into_iter()
            .map(|i| entries[i].name.clone())
            .collect();
        if reverse {
            names.reverse();
        }
        names
    }

    pub async fn start_all(&self) {
        for name in self.ordered_names(false) {
            self.start_one(&name).await;
        }
    }

    async fn start_one(&self, name: &str) {
        let module = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = entries.iter_mut().find(|e| e.name == name) else {
                return;
            };
            if matches!(entry.state, ModuleState::Healthy | ModuleState::Degraded) {
                return;
            }
            entry.module.clone()
        };
        let started = Instant::now();
        let result = match AssertUnwindSafe(module.start()).catch_unwind().await {
            Ok(result) => result,
            Err(_) => Err("modul zakonczyl start panika".to_string()),
        };
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries.iter_mut().find(|e| e.name == name) {
            entry.startup_millis = started.elapsed().as_millis() as u64;
            entry.started_at = epoch();
            match result {
                Ok(()) => entry.state = ModuleState::Healthy,
                Err(err) => {
                    entry.state = ModuleState::Failed;
                    entry.error_count += 1;
                    entry.last_error = err.clone();
                    tracing::error!("[Modules] Modul '{name}' nie wystartowal: {err}");
                }
            }
        }
    }

    async fn stop_one(&self, name: &str) {
        let module = {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = entries.iter_mut().find(|e| e.name == name) else {
                return;
            };
            if matches!(entry.state, ModuleState::Stopped) {
                return;
            }
            entry.state = ModuleState::Stoppable;
            entry.module.clone()
        };
        if AssertUnwindSafe(module.stop())
            .catch_unwind()
            .await
            .is_err()
        {
            tracing::error!("[Modules] Modul '{name}' zakonczyl zatrzymywanie panika.");
        }
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries.iter_mut().find(|e| e.name == name) {
            entry.state = ModuleState::Stopped;
            entry.stopped_at = epoch();
        }
    }

    pub async fn stop_all(&self) {
        for name in self.ordered_names(true) {
            self.stop_one(&name).await;
        }
    }

    pub async fn save_all(&self) {
        let modules: Vec<(String, Arc<dyn BotModule>)> = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries
                .iter()
                .map(|e| (e.name.clone(), e.module.clone()))
                .collect()
        };
        for (_name, module) in modules {
            module.save().await;
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| e.name.clone())
            .collect()
    }

    pub fn status(&self) -> HashMap<String, bool> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| {
                (
                    e.name.clone(),
                    matches!(e.state, ModuleState::Healthy | ModuleState::Degraded),
                )
            })
            .collect()
    }

    pub fn health(&self) -> Vec<ModuleHealth> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| ModuleHealth {
                name: e.name.clone(),
                state: e.state,
                started_at: e.started_at,
                stopped_at: e.stopped_at,
                last_error: e.last_error.clone(),
                error_count: e.error_count,
                startup_millis: e.startup_millis,
                dependencies: e.dependencies.clone(),
                restartable: e.restartable,
            })
            .collect()
    }

    pub fn degrade(&self, name: &str, error: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            && entry.state != ModuleState::Failed
        {
            if entry.state != ModuleState::Degraded {
                entry.error_count += 1;
            }
            entry.state = ModuleState::Degraded;
            entry.last_error = error.to_string();
        }
    }

    pub fn recover(&self, name: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = entries
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            && entry.state == ModuleState::Degraded
        {
            entry.state = ModuleState::Healthy;
            entry.last_error.clear();
        }
    }

    pub async fn restart(&self, name: &str) -> bool {
        let restartable = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name))
                .map(|e| e.restartable)
                .unwrap_or(false)
        };
        if !restartable {
            return false;
        }
        let actual_name = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name))
                .map(|e| e.name.clone())
        };
        let Some(actual_name) = actual_name else {
            return false;
        };
        self.stop_one(&actual_name).await;
        self.start_one(&actual_name).await;
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .iter()
            .find(|e| e.name == actual_name)
            .is_some_and(|e| e.state == ModuleState::Healthy)
    }
}

impl Default for ModuleManager {
    fn default() -> Self {
        Self::new()
    }
}
