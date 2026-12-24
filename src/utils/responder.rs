//! Central interaction lifecycle tracker and structured interaction logging.
//!
//! Every interaction response made through `utils::interaction` helpers goes
//! through this module first. The state is stored per Discord interaction ID
//! and transitions happen before the HTTP call, so two concurrent handlers can
//! never both send an initial response (Discord API error 40060).
//!
//! Autocomplete interactions are tracked separately and accept exactly one
//! autocomplete response and nothing else.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};
use serenity::all::Interaction;

const MAX_ENTRIES: usize = 4096;
const MAX_EVENTS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InteractionKind {
    Command,
    Component,
    Autocomplete,
    Modal,
    Other,
}

impl InteractionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "COMMAND",
            Self::Component => "COMPONENT",
            Self::Autocomplete => "AUTOCOMPLETE",
            Self::Modal => "MODAL",
            Self::Other => "OTHER",
        }
    }

    fn from_interaction(interaction: &Interaction) -> Self {
        match interaction {
            Interaction::Command(_) => Self::Command,
            Interaction::Component(_) => Self::Component,
            Interaction::Autocomplete(_) => Self::Autocomplete,
            Interaction::Modal(_) => Self::Modal,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ResponseState {
    Unacknowledged,
    Deferred,
    Responded,
    Updated,
    Failed,
}

impl ResponseState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unacknowledged => "UNACKNOWLEDGED",
            Self::Deferred => "DEFERRED",
            Self::Responded => "RESPONDED",
            Self::Updated => "UPDATED",
            Self::Failed => "FAILED",
        }
    }
}

pub struct InteractionTrace {
    pub interaction_id: u64,
    pub kind: InteractionKind,
    pub name: String,
    handler: Mutex<String>,
    pub guild_id: Option<u64>,
    pub correlation_id: String,
    pub started: Instant,
}

impl InteractionTrace {
    fn from_interaction(interaction: &Interaction) -> Self {
        let (name, guild_id) = match interaction {
            Interaction::Command(command) => (
                command.data.name.to_string(),
                command.guild_id.map(|guild| guild.get()),
            ),
            Interaction::Autocomplete(command) => (
                command.data.name.to_string(),
                command.guild_id.map(|guild| guild.get()),
            ),
            Interaction::Component(component) => (
                component.data.custom_id.to_string(),
                component.guild_id.map(|guild| guild.get()),
            ),
            Interaction::Modal(modal) => (
                modal.data.custom_id.to_string(),
                modal.guild_id.map(|guild| guild.get()),
            ),
            _ => (String::new(), None),
        };
        let interaction_id = interaction.id().get();
        Self {
            interaction_id,
            kind: InteractionKind::from_interaction(interaction),
            correlation_id: format!("int-{interaction_id}"),
            name,
            handler: Mutex::new(String::new()),
            guild_id,
            started: Instant::now(),
        }
    }

    fn handler_name(&self) -> String {
        self.handler
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

tokio::task_local! {
    static CURRENT_TRACE: Arc<InteractionTrace>;
}

pub async fn with_trace<F: Future>(interaction: &Interaction, future: F) -> F::Output {
    let trace = Arc::new(InteractionTrace::from_interaction(interaction));
    CURRENT_TRACE.scope(trace, future).await
}

pub fn set_handler(handler: impl Into<String>) {
    let value = handler.into();
    let _ = CURRENT_TRACE.try_with(|trace| {
        if let Ok(mut guard) = trace.handler.lock() {
            *guard = value;
        }
    });
}

fn current_trace() -> Option<Arc<InteractionTrace>> {
    CURRENT_TRACE.try_with(|trace| trace.clone()).ok()
}

#[derive(Clone)]
struct Entry {
    interaction_id: u64,
    kind: InteractionKind,
    state: ResponseState,
    command: String,
    handler: String,
    guild_id: Option<u64>,
    correlation_id: String,
    started: Instant,
    last_actor: &'static str,
    attempts: u32,
    last_error_code: Option<u32>,
    last_error: Option<String>,
}

impl Entry {
    fn from_trace(interaction_id: u64, kind: InteractionKind) -> Self {
        let trace = current_trace().filter(|trace| trace.interaction_id == interaction_id);
        match trace {
            Some(trace) => Self {
                interaction_id,
                kind,
                state: ResponseState::Unacknowledged,
                command: trace.name.clone(),
                handler: trace.handler_name(),
                guild_id: trace.guild_id,
                correlation_id: trace.correlation_id.clone(),
                started: trace.started,
                last_actor: "",
                attempts: 0,
                last_error_code: None,
                last_error: None,
            },
            None => Self {
                interaction_id,
                kind,
                state: ResponseState::Unacknowledged,
                command: String::new(),
                handler: String::new(),
                guild_id: None,
                correlation_id: format!("int-{interaction_id}"),
                started: Instant::now(),
                last_actor: "",
                attempts: 0,
                last_error_code: None,
                last_error: None,
            },
        }
    }

    fn effective_handler(&self) -> String {
        if self.handler.trim().is_empty() {
            self.last_actor.to_string()
        } else {
            self.handler.clone()
        }
    }
}

fn entries() -> &'static Mutex<HashMap<u64, Entry>> {
    static ENTRIES: OnceLock<Mutex<HashMap<u64, Entry>>> = OnceLock::new();
    ENTRIES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn entries_guard() -> std::sync::MutexGuard<'static, HashMap<u64, Entry>> {
    entries().lock().unwrap_or_else(|err| err.into_inner())
}

fn prune(map: &mut HashMap<u64, Entry>) {
    while map.len() > MAX_ENTRIES {
        let oldest = map
            .iter()
            .min_by_key(|(_, entry)| entry.started)
            .map(|(id, _)| *id);
        match oldest {
            Some(id) => {
                map.remove(&id);
            }
            None => break,
        }
    }
}

fn entry_or_insert(
    map: &mut HashMap<u64, Entry>,
    interaction_id: u64,
    kind: InteractionKind,
) -> &mut Entry {
    map.entry(interaction_id)
        .or_insert_with(|| Entry::from_trace(interaction_id, kind));
    prune(map);
    let entry = map
        .get_mut(&interaction_id)
        .expect("entry inserted above exists");
    if let Some(trace) = current_trace().filter(|trace| trace.interaction_id == interaction_id) {
        let handler = trace.handler_name();
        if !handler.is_empty() && entry.handler != handler {
            entry.handler = handler;
        }
        if entry.command.is_empty() && !trace.name.is_empty() {
            entry.command = trace.name.clone();
        }
        if entry.guild_id.is_none() {
            entry.guild_id = trace.guild_id;
        }
    }
    entry
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct InteractionEvent {
    timestamp: i64,
    interaction_id: String,
    interaction_type: &'static str,
    command: String,
    handler: String,
    guild_id: Option<u64>,
    action: &'static str,
    phase: &'static str,
    state: &'static str,
    previous_state: Option<&'static str>,
    elapsed_ms: u64,
    correlation_id: String,
    discord_error_code: Option<u32>,
    error: bool,
    message: Option<String>,
}

fn events() -> &'static Mutex<VecDeque<InteractionEvent>> {
    static EVENTS: OnceLock<Mutex<VecDeque<InteractionEvent>>> = OnceLock::new();
    EVENTS.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_EVENTS)))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn emit(
    entry: &Entry,
    action: &'static str,
    phase: &'static str,
    error: bool,
    previous_state: Option<ResponseState>,
    error_code: Option<u32>,
    message: Option<String>,
) {
    let elapsed = entry.started.elapsed();
    let event = InteractionEvent {
        timestamp: now_millis(),
        interaction_id: entry.interaction_id.to_string(),
        interaction_type: entry.kind.as_str(),
        command: entry.command.clone(),
        handler: entry.effective_handler(),
        guild_id: entry.guild_id,
        action,
        phase,
        state: entry.state.as_str(),
        previous_state: previous_state.map(ResponseState::as_str),
        elapsed_ms: elapsed.as_millis() as u64,
        correlation_id: entry.correlation_id.clone(),
        discord_error_code: error_code,
        error,
        message: message.clone(),
    };
    {
        let mut guard = events().lock().unwrap_or_else(|err| err.into_inner());
        if guard.len() >= MAX_EVENTS {
            guard.pop_front();
        }
        guard.push_back(event);
    }
    if let Some(code) = error_code
        && code == 40060
    {
        crate::metrics::metrics()
            .interaction_40060
            .fetch_add(1, Ordering::Relaxed);
    }
    if error {
        tracing::error!(
            target: "interaction",
            interaction_id = entry.interaction_id,
            interaction_type = entry.kind.as_str(),
            command = %entry.command,
            handler = %entry.effective_handler(),
            guild_id = entry.guild_id,
            state = entry.state.as_str(),
            previous_state = previous_state.map(ResponseState::as_str).unwrap_or("NONE"),
            elapsed_ms = elapsed.as_millis() as u64,
            correlation_id = %entry.correlation_id,
            discord_error_code = error_code,
            action = action,
            error = %message.as_deref().unwrap_or(""),
            "interaction error"
        );
    } else if phase == "attempt" {
        tracing::debug!(
            target: "interaction",
            interaction_id = entry.interaction_id,
            interaction_type = entry.kind.as_str(),
            command = %entry.command,
            handler = %entry.effective_handler(),
            guild_id = entry.guild_id,
            state = entry.state.as_str(),
            previous_state = previous_state.map(ResponseState::as_str).unwrap_or("NONE"),
            elapsed_ms = elapsed.as_millis() as u64,
            correlation_id = %entry.correlation_id,
            action = action,
            phase = phase,
            "interaction attempt"
        );
    } else {
        tracing::info!(
            target: "interaction",
            interaction_id = entry.interaction_id,
            interaction_type = entry.kind.as_str(),
            command = %entry.command,
            handler = %entry.effective_handler(),
            guild_id = entry.guild_id,
            state = entry.state.as_str(),
            previous_state = previous_state.map(ResponseState::as_str).unwrap_or("NONE"),
            elapsed_ms = elapsed.as_millis() as u64,
            correlation_id = %entry.correlation_id,
            discord_error_code = error_code,
            action = action,
            phase = phase,
            "interaction response"
        );
    }
}

/// Reserve the single initial response slot for a non-autocomplete
/// interaction. Returns `false` (and logs the rejected attempt) when the
/// interaction was already acknowledged, deferred or failed.
pub fn begin_initial(
    interaction_id: u64,
    kind: InteractionKind,
    actor: &'static str,
    action: &'static str,
    next_state: ResponseState,
) -> bool {
    if kind == InteractionKind::Autocomplete {
        return false;
    }
    if !matches!(
        kind,
        InteractionKind::Command | InteractionKind::Component | InteractionKind::Modal
    ) {
        return false;
    }
    let mut map = entries_guard();
    let entry = entry_or_insert(&mut map, interaction_id, kind);
    let previous = entry.state;
    entry.attempts = entry.attempts.saturating_add(1);
    if previous != ResponseState::Unacknowledged {
        let previous_actor = entry.last_actor;
        entry.last_actor = actor;
        let entry_snapshot = entry.clone();
        drop(map);
        emit(
            &entry_snapshot,
            "duplicate_response_blocked",
            "blocked",
            true,
            Some(previous),
            None,
            Some(format!(
                "Odrzucono ponowna odpowiedz ({action}) przez {actor}; pierwotna odpowiedz: {} ({previous_actor})",
                previous.as_str(),
            )),
        );
        return false;
    }
    entry.state = next_state;
    entry.last_actor = actor;
    entry.last_error = None;
    entry.last_error_code = None;
    let snapshot = entry.clone();
    drop(map);
    emit(
        &snapshot,
        action,
        "attempt",
        false,
        Some(previous),
        None,
        None,
    );
    true
}

/// Reserve the single allowed autocomplete response.
pub fn begin_autocomplete(interaction_id: u64) -> bool {
    let mut map = entries_guard();
    let entry = entry_or_insert(&mut map, interaction_id, InteractionKind::Autocomplete);
    let previous = entry.state;
    entry.attempts = entry.attempts.saturating_add(1);
    if previous != ResponseState::Unacknowledged {
        entry.last_actor = "autocomplete";
        let snapshot = entry.clone();
        drop(map);
        emit(
            &snapshot,
            "duplicate_autocomplete_blocked",
            "blocked",
            true,
            Some(previous),
            None,
            Some("Odrzucono druga odpowiedz autocomplete dla tej samej interakcji".to_string()),
        );
        return false;
    }
    entry.kind = InteractionKind::Autocomplete;
    entry.state = ResponseState::Responded;
    entry.last_actor = "autocomplete";
    let snapshot = entry.clone();
    drop(map);
    emit(
        &snapshot,
        "autocomplete_response",
        "attempt",
        false,
        Some(previous),
        None,
        None,
    );
    true
}

/// Check whether editing the original response or sending a follow-up is
/// allowed. Both require the interaction to be acknowledged first.
pub fn allow_edit_or_followup(
    interaction_id: u64,
    kind: InteractionKind,
    actor: &'static str,
    action: &'static str,
) -> bool {
    if kind == InteractionKind::Autocomplete {
        return false;
    }
    let mut map = entries_guard();
    let entry = entry_or_insert(&mut map, interaction_id, kind);
    let previous = entry.state;
    entry.attempts = entry.attempts.saturating_add(1);
    if matches!(
        previous,
        ResponseState::Unacknowledged | ResponseState::Failed
    ) {
        entry.last_actor = actor;
        let snapshot = entry.clone();
        drop(map);
        emit(
            &snapshot,
            "unacknowledged_edit_blocked",
            "blocked",
            true,
            Some(previous),
            None,
            Some(format!(
                "Odrzucono {action} ({actor}) przed potwierdzeniem interakcji (stan {})",
                previous.as_str()
            )),
        );
        return false;
    }
    let snapshot = entry.clone();
    drop(map);
    emit(
        &snapshot,
        action,
        "attempt",
        false,
        Some(previous),
        None,
        None,
    );
    true
}

/// Record the outcome of an interaction HTTP call.
pub fn finish(
    interaction_id: u64,
    actor: &'static str,
    action: &'static str,
    result: &Result<(), serenity::Error>,
) {
    match result {
        Ok(()) => {
            let mut map = entries_guard();
            if let Some(entry) = map.get_mut(&interaction_id) {
                let previous = entry.state;
                entry.last_actor = actor;
                entry.last_error = None;
                entry.last_error_code = None;
                // Udana edycja/aktualizacja odroczonej odpowiedzi kończy lifecycle
                // stanem UPDATED (zamiast pozostawania w DEFERRED).
                if matches!(action, "edit_original" | "update_message")
                    && matches!(
                        previous,
                        ResponseState::Deferred | ResponseState::Responded | ResponseState::Updated
                    )
                {
                    entry.state = ResponseState::Updated;
                }
                let snapshot = entry.clone();
                drop(map);
                emit(
                    &snapshot,
                    action,
                    "success",
                    false,
                    Some(previous),
                    None,
                    None,
                );
            }
        }
        Err(error) => {
            let (code, message) = classify_error(error);
            let mut map = entries_guard();
            let Some(entry) = map.get_mut(&interaction_id) else {
                drop(map);
                tracing::error!(
                    target: "interaction",
                    interaction_id,
                    action,
                    discord_error_code = code,
                    error = %message,
                    "interaction error without tracked state"
                );
                if code == Some(40060) {
                    crate::metrics::metrics()
                        .interaction_40060
                        .fetch_add(1, Ordering::Relaxed);
                }
                return;
            };
            let previous = entry.state;
            entry.last_actor = actor;
            entry.last_error_code = code;
            entry.last_error = Some(message.clone());
            if code == Some(40060) {
                entry.state = ResponseState::Responded;
            } else if action == "autocomplete_response" {
                // Błąd przed wysłaniem odpowiedzi autocomplete: wróć do stanu
                // UNACKNOWLEDGED, aby centralny dispatcher mógł wysłać pustą listę.
                entry.state = ResponseState::Unacknowledged;
            } else if matches!(
                previous,
                ResponseState::Unacknowledged
                    | ResponseState::Deferred
                    | ResponseState::Responded
                    | ResponseState::Updated
            ) && matches!(
                action,
                "initial_response" | "defer" | "defer_ephemeral" | "modal_response"
            ) {
                entry.state = ResponseState::Failed;
            }
            let snapshot = entry.clone();
            drop(map);
            emit(
                &snapshot,
                action,
                "failure",
                true,
                Some(previous),
                code,
                Some(message),
            );
        }
    }
}

pub fn classify_error(error: &serenity::Error) -> (Option<u32>, String) {
    match error {
        serenity::Error::Http(serenity::all::HttpError::UnsuccessfulRequest(response)) => {
            let code = if response.error.code
                == serenity::all::JsonErrorCode::InteractionAlreadyAcknowledged
            {
                Some(40060)
            } else {
                serde_json::to_value(&response.error.code)
                    .ok()
                    .and_then(|value| value.as_u64())
                    .map(|value| value.min(u32::MAX as u64) as u32)
            };
            (
                code,
                format!(
                    "{} (HTTP {}, Discord {})",
                    response.error.message,
                    response.status_code.as_u16(),
                    code.map(|value| value.to_string())
                        .unwrap_or_else(|| "unknown".to_string())
                ),
            )
        }
        other => (None, other.to_string()),
    }
}

/// Mark an interaction as failed before any response was sent (for example a
/// handler panic or timeout) and log the technical reason.
pub fn mark_failed(interaction_id: u64, actor: &'static str, action: &'static str, message: &str) {
    let mut map = entries_guard();
    let kind = InteractionKind::Other;
    let entry = entry_or_insert(&mut map, interaction_id, kind);
    let previous = entry.state;
    entry.state = ResponseState::Failed;
    entry.last_actor = actor;
    entry.last_error = Some(message.to_string());
    let snapshot = entry.clone();
    drop(map);
    emit(
        &snapshot,
        action,
        "failure",
        true,
        Some(previous),
        None,
        Some(message.to_string()),
    );
}

pub fn response_state(interaction_id: u64) -> ResponseState {
    entries_guard()
        .get(&interaction_id)
        .map(|entry| entry.state)
        .unwrap_or(ResponseState::Unacknowledged)
}

pub fn is_acknowledged(interaction_id: u64) -> bool {
    matches!(
        response_state(interaction_id),
        ResponseState::Deferred | ResponseState::Responded | ResponseState::Updated
    )
}

pub fn needs_autocomplete_fallback(interaction_id: u64) -> bool {
    match entries_guard().get(&interaction_id) {
        None => true,
        Some(entry) => {
            entry.state == ResponseState::Unacknowledged
                || (entry.state == ResponseState::Failed && entry.last_error_code != Some(40060))
        }
    }
}

pub fn start_time(interaction_id: u64) -> Option<Instant> {
    current_trace()
        .filter(|trace| trace.interaction_id == interaction_id)
        .map(|trace| trace.started)
        .or_else(|| {
            entries_guard()
                .get(&interaction_id)
                .map(|entry| entry.started)
        })
}

pub fn clear_for_tests() {
    entries_guard().clear();
    events()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clear();
}

pub fn interaction_diagnostics() -> Value {
    let map = entries_guard();
    let mut states = serde_json::Map::new();
    for state in [
        ResponseState::Unacknowledged,
        ResponseState::Deferred,
        ResponseState::Responded,
        ResponseState::Updated,
        ResponseState::Failed,
    ] {
        let count = map.values().filter(|entry| entry.state == state).count();
        states.insert(state.as_str().to_string(), json!(count));
    }
    let tracked = map.len();
    drop(map);

    let guard = events().lock().unwrap_or_else(|err| err.into_inner());
    let recent_events: Vec<Value> = guard
        .iter()
        .rev()
        .take(80)
        .map(|event| serde_json::to_value(event).unwrap_or(Value::Null))
        .collect();
    let recent_errors: Vec<Value> = guard
        .iter()
        .rev()
        .filter(|event| event.error)
        .take(60)
        .map(|event| serde_json::to_value(event).unwrap_or(Value::Null))
        .collect();
    let with_code = |code: u32| {
        guard
            .iter()
            .rev()
            .filter(|event| event.discord_error_code == Some(code))
            .take(30)
            .map(|event| serde_json::to_value(event).unwrap_or(Value::Null))
            .collect::<Vec<_>>()
    };
    let errors_40060 = with_code(40060);
    json!({
        "trackedInteractions": tracked,
        "states": states,
        "recentEvents": recent_events,
        "recentErrors": recent_errors,
        "discord40060Events": errors_40060,
        "discord40060Total": crate::metrics::metrics().interaction_40060.load(Ordering::Relaxed),
    })
}
