//! Centralny rejestr zadań cyklicznych.
//!
//! Pętle w tle raportują tutaj każdy przebieg (czas, wynik, błąd), a dashboard
//! czyta rzeczywiste statusy zamiast statycznej listy. Wybrane zadania można
//! uruchomić ręcznie przez `trigger`.

use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use futures::FutureExt;
use serde_json::{Value, json};

#[derive(Clone, Debug)]
struct TaskDef {
    id: &'static str,
    name: &'static str,
    module: &'static str,
    description: &'static str,
    interval_seconds: u64,
    manual: bool,
}

#[derive(Clone, Debug, Default)]
struct TaskState {
    running: bool,
    last_run_at: i64,
    last_finished_at: i64,
    last_duration_ms: u64,
    last_status: String,
    last_error: String,
    last_trigger: String,
    run_count: u64,
    error_count: u64,
}

struct Registry {
    defs: Vec<TaskDef>,
    states: HashMap<&'static str, TaskState>,
}

fn epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn builtin_defs() -> Vec<TaskDef> {
    vec![
        TaskDef {
            id: "save_all",
            name: "Cykliczny zapis danych",
            module: "storage",
            description: "Zapisuje dane modułów, magazyny JSON i konfigurację na dysk.",
            interval_seconds: 60,
            manual: true,
        },
        TaskDef {
            id: "collection_expiry",
            name: "Wygaszanie losowań kolekcji",
            module: "kolekcja",
            description: "Oznacza wygasłe karty losowań jako EXPIRED i zwalnia limity.",
            interval_seconds: 30,
            manual: true,
        },
        TaskDef {
            id: "daily_question",
            name: "Pytanie dnia – publikacja",
            module: "pytanie dnia",
            description: "Publikuje losowe pytanie o skonfigurowanej godzinie.",
            interval_seconds: 30,
            manual: true,
        },
        TaskDef {
            id: "weekly_ranking",
            name: "Reset rankingu tygodniowego",
            module: "ranking tygodniowy",
            description: "Resetuje ranking w poniedziałek po rozpoczęciu nowego tygodnia.",
            interval_seconds: 30,
            manual: true,
        },
        TaskDef {
            id: "wrapped_scheduler",
            name: "Publikacja Wrapped (harmonogram)",
            module: "wrapped scheduler",
            description: "Sprawdza harmonogram publikacji Wrapped (tydzień/miesiąc/rok).",
            interval_seconds: 60,
            manual: true,
        },
        TaskDef {
            id: "progression_scheduler",
            name: "Progresja: tick i powiadomienia",
            module: "progression scheduler",
            description: "Wygasza efekty i rezerwacje, rozlicza aukcje i wysyła powiadomienia DM.",
            interval_seconds: 30,
            manual: true,
        },
        TaskDef {
            id: "workflows_scheduler",
            name: "Automatyzacje: harmonogram",
            module: "workflows scheduler",
            description: "Uruchamia automatyzacje czasowe i wyzwalacze harmonogramu.",
            interval_seconds: 30,
            manual: true,
        },
        TaskDef {
            id: "backups_scheduler",
            name: "Backupy serwera",
            module: "server backups scheduler",
            description: "Automatyczne kopie zapasowe serwera.",
            interval_seconds: 1800,
            manual: true,
        },
        TaskDef {
            id: "release_backup",
            name: "Automatyczna kopia danych (release)",
            module: "release",
            description: "Tworzy automatyczną kopię danych w interwale z konfiguracji.",
            interval_seconds: 1800,
            manual: true,
        },
        TaskDef {
            id: "message_logs_cleanup",
            name: "Porządkowanie archiwum wiadomości",
            module: "message logs",
            description: "Usuwa wpisy i załączniki starsze niż retencja logów wiadomości.",
            interval_seconds: 21_600,
            manual: true,
        },
        TaskDef {
            id: "voice_tick",
            name: "Naliczanie czasu voice",
            module: "analityka",
            description: "Zapisuje sesje voice i statystyki godzinowe.",
            interval_seconds: 60,
            manual: true,
        },
        TaskDef {
            id: "anime_publish",
            name: "Anime: publikacja harmonogramu",
            module: "anime scheduler",
            description: "Publikuje dzienny harmonogram premier anime.",
            interval_seconds: 30,
            manual: false,
        },
        TaskDef {
            id: "anime_update",
            name: "Anime: aktualizacja AniList",
            module: "anime scheduler",
            description: "Odświeża dane AniList zgodnie z ustawieniem updateMinutes.",
            interval_seconds: 1800,
            manual: false,
        },
        TaskDef {
            id: "anime_notifications",
            name: "Anime: powiadomienia subskrypcji",
            module: "anime scheduler",
            description: "Wysyła powiadomienia o nadchodzących i nowych odcinkach.",
            interval_seconds: 300,
            manual: false,
        },
        TaskDef {
            id: "anime_pool_sync",
            name: "Anime Collection: synchronizacja puli",
            module: "kolekcja",
            description: "Uzupełnia lokalną pulę postaci z AniList zgodnie z poolTargetSize i poolRefreshHours (sekwencyjnie, z limitem API).",
            interval_seconds: 300,
            manual: true,
        },
        TaskDef {
            id: "gateway_metrics",
            name: "Gateway: pomiar ping",
            module: "runtime",
            description: "Aktualizuje metrykę opóźnienia gatewaya.",
            interval_seconds: 15,
            manual: false,
        },
    ]
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let defs = builtin_defs();
        let mut states = HashMap::new();
        for def in &defs {
            states.insert(def.id, TaskState::default());
        }
        Mutex::new(Registry { defs, states })
    })
}

/// Inicjalizuje rejestr wcześnie, aby zadania były widoczne jeszcze przed pierwszym przebiegiem.
pub fn init() {
    let _ = registry();
}

/// Rejestruje dodatkowe zadanie (używane głównie w testach i rozszerzeniach).
pub fn register(
    id: &'static str,
    name: &'static str,
    module: &'static str,
    description: &'static str,
    interval_seconds: u64,
    manual: bool,
) {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    if reg.defs.iter().any(|def| def.id == id) {
        return;
    }
    reg.defs.push(TaskDef {
        id,
        name,
        module,
        description,
        interval_seconds: interval_seconds.max(1),
        manual,
    });
    reg.states.entry(id).or_default();
}

pub fn set_interval(id: &str, interval_seconds: u64) {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(def) = reg.defs.iter_mut().find(|def| def.id == id) {
        def.interval_seconds = interval_seconds.max(1);
    }
}

/// Strażnik pojedynczego przebiegu zadania. `finish` zapisuje wynik; `Drop`
/// oznacza przebieg jako przerwany (np. przez panikę).
pub struct RunGuard {
    id: &'static str,
    started: Instant,
    done: bool,
}

impl RunGuard {
    pub fn finish(mut self, result: Result<(), String>) {
        self.complete(result);
    }

    fn complete(&mut self, result: Result<(), String>) {
        if self.done {
            return;
        }
        self.done = true;
        let duration_ms = self.started.elapsed().as_millis() as u64;
        let finished_at = epoch();
        let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        let state = reg.states.entry(self.id).or_default();
        state.running = false;
        state.last_finished_at = finished_at;
        state.last_duration_ms = duration_ms;
        match result {
            Ok(()) => {
                state.last_status = "success".into();
                state.last_error.clear();
            }
            Err(err) => {
                state.last_status = "error".into();
                state.error_count = state.error_count.saturating_add(1);
                state.last_error = err;
            }
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if !self.done {
            self.complete(Err("Zadanie przerwane lub zakończone paniką.".into()));
        }
    }
}

/// Rozpoczyna przebieg zadania (np. gdy pętla ma własną logikę wyniku).
pub fn begin(id: &'static str, trigger: &str) -> RunGuard {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    let state = reg.states.entry(id).or_default();
    state.running = true;
    state.last_run_at = epoch();
    state.last_trigger = trigger.to_string();
    state.run_count = state.run_count.saturating_add(1);
    drop(reg);
    RunGuard {
        id,
        started: Instant::now(),
        done: false,
    }
}

/// Uruchamia przyszłość jako zadanie rejestru, przechwytując paniki i zapisując wynik.
pub async fn run<F>(id: &'static str, trigger: &str, future: F) -> Result<(), String>
where
    F: Future<Output = Result<(), String>>,
{
    let guard = begin(id, trigger);
    let result = match AssertUnwindSafe(future).catch_unwind().await {
        Ok(result) => result,
        Err(_) => Err("Zadanie zakończyło się paniką.".to_string()),
    };
    let recorded = result.clone();
    guard.finish(recorded);
    result
}

pub fn is_registered(id: &str) -> bool {
    let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    reg.defs.iter().any(|def| def.id == id)
}

fn task_json(def: &TaskDef, state: &TaskState) -> Value {
    let next_run_at = if state.last_run_at > 0 {
        Value::from(state.last_run_at + def.interval_seconds as i64)
    } else {
        Value::Null
    };
    json!({
        "id": def.id,
        "name": def.name,
        "module": def.module,
        "description": def.description,
        "intervalSeconds": def.interval_seconds,
        "enabled": true,
        "manual": def.manual,
        "running": state.running,
        "lastRunAt": if state.last_run_at > 0 { Value::from(state.last_run_at) } else { Value::Null },
        "lastFinishedAt": if state.last_finished_at > 0 { Value::from(state.last_finished_at) } else { Value::Null },
        "lastDurationMs": if state.last_finished_at > 0 { Value::from(state.last_duration_ms) } else { Value::Null },
        "nextRunAt": if state.running { Value::Null } else { next_run_at },
        "lastStatus": if state.last_status.is_empty() { "idle" } else { state.last_status.as_str() },
        "lastError": state.last_error,
        "lastTrigger": if state.last_trigger.is_empty() { "none" } else { state.last_trigger.as_str() },
        "runCount": state.run_count,
        "errorCount": state.error_count,
    })
}

pub fn list() -> Value {
    let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    let items: Vec<Value> = reg
        .defs
        .iter()
        .map(|def| {
            let state = reg.states.get(def.id).cloned().unwrap_or_default();
            task_json(def, &state)
        })
        .collect();
    let running = items
        .iter()
        .filter(|item| item.get("running").and_then(Value::as_bool) == Some(true))
        .count();
    let errors = items
        .iter()
        .filter(|item| item.get("lastStatus").and_then(Value::as_str) == Some("error"))
        .count();
    let manual = items
        .iter()
        .filter(|item| item.get("manual").and_then(Value::as_bool) == Some(true))
        .count();
    json!({
        "items": items,
        "summary": {
            "total": items.len(),
            "running": running,
            "lastError": errors,
            "manual": manual,
        }
    })
}

pub fn summary() -> Value {
    list().get("summary").cloned().unwrap_or_else(|| json!({}))
}

/// Ręczne uruchomienie zadania z dashboardu.
pub async fn trigger(id: &str) -> Result<Value, String> {
    let (static_id, manual, name) = {
        let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        let Some(def) = reg.defs.iter().find(|def| def.id == id) else {
            return Err(format!("Nieznane zadanie: {id}"));
        };
        (def.id, def.manual, def.name.to_string())
    };
    if !manual {
        return Err("To zadanie nie obsługuje ręcznego uruchomienia.".into());
    }
    let started = Instant::now();
    let result = match static_id {
        "save_all" => {
            tokio::task::spawn_blocking(|| {
                if let Some(state) = crate::state::try_state() {
                    state.save_all();
                }
                futures::executor::block_on(crate::module_manager().save_all());
            })
            .await
            .map_err(|err| format!("Zapis danych nie powiódł się: {err}"))
        }
        "collection_expiry" => {
            tokio::task::spawn_blocking(|| {
                let now = crate::storage::collection::now_epoch();
                crate::storage::collection::expire_stale_rolls(None, now);
            })
            .await
            .map_err(|err| format!("Wygaszanie losowań nie powiodło się: {err}"))
        }
        "daily_question" => crate::modules::schedulers::daily_question_tick().await,
        "weekly_ranking" => {
            crate::modules::schedulers::weekly_tick();
            Ok(())
        }
        "wrapped_scheduler" => {
            crate::modules::wrapped_scheduler::check();
            Ok(())
        }
        "progression_scheduler" => crate::modules::progression_scheduler::tick_once().await,
        "workflows_scheduler" => {
            crate::events::workflows::schedule_tick().await;
            Ok(())
        }
        "backups_scheduler" => {
            crate::systems::backups::auto_tick().await;
            Ok(())
        }
        "release_backup" => tokio::task::spawn_blocking(crate::web::release::backup_auto_tick)
            .await
            .map_err(|err| format!("Kopia danych nie powiodła się: {err}")),
        "message_logs_cleanup" => tokio::task::spawn_blocking(|| {
            crate::logs::service().cleanup();
        })
        .await
        .map_err(|err| format!("Porządkowanie logów nie powiodło się: {err}")),
        "voice_tick" => {
            crate::events::tracking::voice_tick();
            Ok(())
        }
        "anime_pool_sync" => crate::systems::anime_pool::pool_sync_task().await,
        _ => Err("Brak procedury ręcznego uruchomienia dla tego zadania.".into()),
    };
    let finished = crate::systems::scheduler::run(static_id, "manual", async { result }).await;
    match finished {
        Ok(()) => Ok(json!({
            "ok": true,
            "id": id,
            "name": name,
            "durationMs": started.elapsed().as_millis() as u64,
        })),
        Err(err) => Err(err),
    }
}
