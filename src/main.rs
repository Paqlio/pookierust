#![allow(non_snake_case)]
#![recursion_limit = "512"]

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures::FutureExt;
use serenity::all::{ActivityData, Context, EventHandler, FullEvent, GatewayIntents, Interaction};
use serenity::secrets::Token;
use serenity::{Client, async_trait};
use sha2::{Digest, Sha256};

pub mod bench;
pub mod config;
pub mod core;
pub mod logging;
pub mod logs;
pub mod managers;
pub mod metrics;
pub mod models;
pub mod runtime;
pub mod state;
pub mod states;
pub mod storage;
pub mod ui;
pub mod utils;

#[cfg(test)]
mod tests;

pub mod commands {
    include!(concat!(env!("OUT_DIR"), "/commands_mod.rs"));
}
pub mod events {
    include!(concat!(env!("OUT_DIR"), "/events_mod.rs"));
}
pub mod modules {
    include!(concat!(env!("OUT_DIR"), "/modules_mod.rs"));
}
pub mod systems {
    include!(concat!(env!("OUT_DIR"), "/systems_mod.rs"));
}
pub mod web {
    include!(concat!(env!("OUT_DIR"), "/web_mod.rs"));
}

use managers::commands::CommandManager;
use managers::events::EventManager;
use managers::modules::ModuleManager;
use managers::save::start_save_loop;
use state::init_state;
use ui::assets::extract_defaults;

static COMMANDS: OnceLock<Arc<CommandManager>> = OnceLock::new();
static EVENTS: OnceLock<Arc<EventManager>> = OnceLock::new();
static MODULES: OnceLock<Arc<ModuleManager>> = OnceLock::new();

pub fn command_manager() -> &'static Arc<CommandManager> {
    COMMANDS.get_or_init(|| Arc::new(CommandManager::new()))
}

pub fn event_manager() -> &'static Arc<EventManager> {
    EVENTS.get_or_init(|| Arc::new(EventManager::new()))
}

pub fn module_manager() -> &'static Arc<ModuleManager> {
    MODULES.get_or_init(|| Arc::new(ModuleManager::new()))
}

pub fn data_dir() -> PathBuf {
    state::state().data_dir.clone()
}

pub fn config_snapshot() -> config::Settings {
    state::state().settings()
}

pub fn config_shared() -> Arc<config::Settings> {
    state::state().settings_shared()
}

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

fn interaction_semaphore() -> &'static Arc<tokio::sync::Semaphore> {
    static SEM: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(256)))
}

struct BotEventHandler;

#[async_trait]
impl EventHandler for BotEventHandler {
    async fn dispatch(&self, ctx: &Context, event: &FullEvent) {
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            return;
        }
        if let FullEvent::InteractionCreate { interaction, .. } = event {
            let manager = command_manager().clone();
            let ctx = ctx.clone();
            let interaction = interaction.clone();
            metrics::metrics()
                .events_total
                .fetch_add(1, Ordering::Relaxed);
            let event_owned = event.clone();
            let Ok(interaction_permit) = Arc::clone(interaction_semaphore()).try_acquire_owned()
            else {
                metrics::metrics()
                    .interactions_rejected
                    .fetch_add(1, Ordering::Relaxed);
                tracing::warn!(
                    "[Router] Odrzucono interakcje - limit 256 rownoleglych interakcji osiagniety."
                );
                let overload_ctx = ctx.clone();
                let overload_interaction = interaction.clone();
                tokio::spawn(async move {
                    crate::utils::interaction::with_response_timer(
                        crate::utils::responder::with_trace(&overload_interaction, async {
                            crate::utils::interaction::reply_overloaded(
                                &overload_ctx,
                                &overload_interaction,
                            )
                            .await;
                        }),
                    )
                    .await;
                });
                return;
            };
            tokio::spawn(async move {
                let _permit = interaction_permit;
                let trace_interaction = interaction.clone();
                crate::utils::interaction::with_response_timer(
                    crate::utils::responder::with_trace(&trace_interaction, async move {
                        metrics::metrics()
                            .commands_total
                            .fetch_add(1, Ordering::Relaxed);
                        let start = Instant::now();
                        if let Err(err) = handle_dedup(&interaction) {
                            metrics::metrics()
                                .interactions_duplicate
                                .fetch_add(1, Ordering::Relaxed);
                            tracing::warn!("[Router] {err}");
                            return;
                        }
                        let result = match &interaction {
                            Interaction::Command(command) => {
                                if manager.command(command.data.name.as_str()).is_some() {
                                    AssertUnwindSafe(manager.dispatch(&ctx, &interaction))
                                        .catch_unwind()
                                        .await
                                } else {
                                    Ok(())
                                }
                            }
                            _ => {
                                AssertUnwindSafe(manager.dispatch(&ctx, &interaction))
                                    .catch_unwind()
                                    .await
                            }
                        };
                        if result.is_err() {
                            metrics::metrics()
                                .command_errors
                                .fetch_add(1, Ordering::Relaxed);
                            tracing::error!("[Router] Obsluga interakcji zakonczyla sie panika.");
                            let interaction_id = interaction.id().get();
                            if crate::utils::responder::needs_autocomplete_fallback(interaction_id)
                                && !matches!(interaction, Interaction::Autocomplete(_))
                            {
                                let fallback_ctx = ctx.clone();
                                let fallback_interaction = interaction.clone();
                                tokio::spawn(async move {
                                    crate::utils::interaction::reply_overloaded(
                                        &fallback_ctx,
                                        &fallback_interaction,
                                    )
                                    .await;
                                });
                            }
                        }
                        // Exactly one dispatch for InteractionCreate event handlers (custom
                        // commands, workflow triggers). The previous implementation spawned
                        // EventManager and then also called it synchronously, which executed
                        // handlers twice and caused duplicate interaction responses.
                        event_manager().dispatch(&ctx, &event_owned).await;
                        if let Interaction::Autocomplete(command) = &interaction
                            && crate::utils::responder::needs_autocomplete_fallback(
                                command.id.get(),
                            )
                        {
                            crate::utils::responder::set_handler(format!(
                                "autocomplete_fallback:{}",
                                command.data.name
                            ));
                            let fallback = tokio::time::timeout(
                                crate::utils::interaction::autocomplete_deadline(),
                                crate::utils::interaction::respond_autocomplete(
                                    &ctx,
                                    command,
                                    Vec::new(),
                                ),
                            )
                            .await;
                            if fallback.is_err() {
                                tracing::error!(
                                    target: "interaction",
                                    interaction_id = command.id.get(),
                                    command = command.data.name.as_str(),
                                    handler = "autocomplete_fallback",
                                    "nie udalo sie wyslac awaryjnej pustej odpowiedzi autocomplete"
                                );
                            }
                        }
                        let elapsed = start.elapsed();
                        metrics::metrics().commands.record(elapsed);
                        if elapsed > Duration::from_millis(1500) {
                            tracing::warn!(
                                "[Router] Wolna obsluga interakcji: {} ms",
                                elapsed.as_millis()
                            );
                        }
                    }),
                )
                .await;
            });
            return;
        }
        let event_start = Instant::now();
        metrics::metrics()
            .events_total
            .fetch_add(1, Ordering::Relaxed);
        event_manager().dispatch(ctx, event).await;
        metrics::metrics().events.record(event_start.elapsed());
    }
}

fn handle_dedup(interaction: &Interaction) -> Result<(), String> {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    type Processed = Mutex<(HashMap<String, Instant>, VecDeque<String>)>;
    static PROCESSED: OnceLock<Processed> = OnceLock::new();
    let store = PROCESSED.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())));
    let id = interaction.id().to_string();
    let Ok(mut guard) = store.lock() else {
        return Ok(());
    };
    let now = Instant::now();
    if let Some(previous) = guard.0.get(&id)
        && now.duration_since(*previous) < Duration::from_millis(3000)
    {
        return Err(format!("Duplikat interakcji {id}"));
    }
    guard.0.insert(id.clone(), now);
    guard.1.push_back(id);
    while guard.1.len() > 1024 {
        if let Some(old) = guard.1.pop_front() {
            guard.0.remove(&old);
        }
    }
    Ok(())
}

struct CommandSyncState {
    verified: bool,
    running: bool,
    attempts: u32,
}

fn command_sync_state() -> &'static tokio::sync::Mutex<CommandSyncState> {
    static STATE: OnceLock<tokio::sync::Mutex<CommandSyncState>> = OnceLock::new();
    STATE.get_or_init(|| {
        tokio::sync::Mutex::new(CommandSyncState {
            verified: false,
            running: false,
            attempts: 0,
        })
    })
}

pub async fn ensure_commands_registered(ctx: &Context, guild_ids: &[serenity::all::GuildId]) {
    {
        let mut state = command_sync_state().lock().await;
        if state.verified || state.running {
            return;
        }
        state.running = true;
    }
    let mut attempt = 0u32;
    loop {
        attempt = attempt.saturating_add(1);
        match register_commands_once(ctx, guild_ids).await {
            Ok(()) => {
                let mut state = command_sync_state().lock().await;
                state.verified = true;
                state.running = false;
                state.attempts = 0;
                return;
            }
            Err(err) => {
                let mut state = command_sync_state().lock().await;
                state.attempts = state.attempts.saturating_add(attempt);
                let total_attempts = state.attempts;
                if attempt >= 5 {
                    state.running = false;
                    tracing::error!(
                        "[Commands] Nie udalo sie zarejestrowac komend po {total_attempts} probach: {err}"
                    );
                    return;
                }
                drop(state);
                let base = 5u64.saturating_mul(1u64 << (attempt - 1).min(5));
                let delay = base.min(120) * 1000 + rand::random_range(0..500);
                tracing::warn!(
                    "[Commands] Rejestracja komend nie powiodla sie (proba {attempt}): {err}. Ponowie za {} ms.",
                    delay
                );
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
        }
    }
}

pub(crate) fn definitions_hash(definitions: &[serenity::all::CreateCommand<'static>]) -> String {
    let mut hasher = Sha256::new();
    for definition in definitions {
        let value = serde_json::to_value(definition).unwrap_or(serde_json::Value::Null);
        hasher.update(value.to_string().as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

fn command_definition_name(definition: &serenity::all::CreateCommand<'static>) -> Option<String> {
    serde_json::to_value(definition).ok().and_then(|value| {
        value
            .get("name")
            .and_then(|name| name.as_str())
            .map(str::to_string)
    })
}

fn expected_guild_command_names(
    guild_key: &str,
    builtins: &[serenity::all::CreateCommand<'static>],
) -> Vec<String> {
    let mut names: Vec<String> = builtins
        .iter()
        .filter_map(command_definition_name)
        .collect();
    let custom = crate::events::custom_commands::build_guild_commands(guild_key)
        .iter()
        .filter_map(command_definition_name)
        .collect::<Vec<_>>();
    names.extend(custom);
    names.sort();
    names.dedup();
    names.truncate(100);
    names
}

async fn register_commands_once(
    ctx: &Context,
    guild_ids: &[serenity::all::GuildId],
) -> Result<(), String> {
    let commands = command_manager();
    let definitions = commands.definitions();
    let hash = definitions_hash(&definitions);
    let mut targets = if guild_ids.is_empty() {
        ctx.cache.guilds().to_vec()
    } else {
        guild_ids.to_vec()
    };
    targets.sort_by_key(|guild_id| guild_id.get());
    targets.dedup();
    if targets.is_empty() {
        return Err("Brak serwerow do rejestracji komend serwerowych.".to_string());
    }

    // Globalne komendy naleza wylacznie do tej aplikacji - czyscimy je, aby nie bylo duplikatow.
    match serenity::all::Command::get_global_commands(&ctx.http).await {
        Ok(globals) => {
            if !globals.is_empty() {
                serenity::all::Command::set_global_commands(&ctx.http, &[])
                    .await
                    .map_err(|err| format!("set_global_commands([]): {err}"))?;
                tracing::info!(
                    "[Commands] Usunieto {} globalnych komend (przechodzimy na komendy serwerowe).",
                    globals.len()
                );
            }
        }
        Err(err) => return Err(format!("get_global_commands: {err}")),
    }

    let guild_key = targets
        .iter()
        .map(|guild_id| guild_id.get().to_string())
        .collect::<Vec<_>>()
        .join(",");
    let full_hash = format!("guilds:{guild_key}:{hash}");
    let hash_file = data_dir().join("commands.hash");
    let stored = match tokio::fs::read_to_string(&hash_file).await {
        Ok(text) => text.trim().to_string(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            tracing::warn!("[Commands] Nie udalo sie odczytac commands.hash: {err}");
            String::new()
        }
    };
    let mut unchanged = stored == full_hash;
    if unchanged {
        for guild_id in &targets {
            let expected = expected_guild_command_names(&guild_id.get().to_string(), &definitions);
            let existing = guild_id
                .get_commands(&ctx.http)
                .await
                .map_err(|err| format!("get_guild_commands({}): {err}", guild_id.get()))?;
            let mut names: Vec<String> = existing
                .into_iter()
                .map(|command| command.name.to_string())
                .collect();
            names.sort();
            names.dedup();
            if names != expected {
                unchanged = false;
                break;
            }
        }
    }
    if unchanged {
        tracing::info!(
            "[Commands] Komendy bez zmian - pomijam rejestracje ({} na {} serwerach).",
            definitions.len(),
            targets.len()
        );
        return Ok(());
    }

    for guild_id in &targets {
        let guild_key = guild_id.to_string();
        let mut guild_definitions = definitions.clone();
        let custom = crate::events::custom_commands::build_guild_commands(&guild_key);
        let custom_count = custom.len();
        guild_definitions.extend(custom);
        guild_definitions.truncate(100);
        let registered = guild_id
            .set_commands(&ctx.http, &guild_definitions)
            .await
            .map_err(|err| format!("set_guild_commands({}): {err}", guild_id.get()))?;
        tracing::info!(
            "[Commands] Zarejestrowano {} komend na serwerze {} (w tym {} custom).",
            registered.len(),
            guild_id.get(),
            custom_count
        );
    }
    let hash_path = hash_file.clone();
    let hash_value = full_hash.clone();
    let write_result = tokio::task::spawn_blocking(move || {
        crate::storage::json::atomic_write(&hash_path, hash_value.as_bytes())
    })
    .await
    .map_err(|err| err.to_string())
    .and_then(|result| result.map_err(|err| err.to_string()));
    if let Err(err) = write_result {
        tracing::warn!("[Commands] Nie udalo sie zapisac commands.hash: {err}");
    }
    Ok(())
}

fn parse_data_dir() -> PathBuf {
    let args: Vec<String> = std::env::args().collect();
    for pair in args.windows(2) {
        if pair[0] == "--data" {
            return PathBuf::from(&pair[1]);
        }
    }
    if let Ok(dir) = std::env::var("POOKIE_DATA_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("data")
}

fn token_from_env_or_config() -> String {
    for key in ["POOKIE_DISCORD_TOKEN", "DISCORD_TOKEN"] {
        if let Ok(value) = std::env::var(key)
            && !value.trim().is_empty()
        {
            return value.trim().to_string();
        }
    }
    let cfg = &state::state().config;
    let token = cfg.get_string("bot.token", "");
    if !token.trim().is_empty() {
        tracing::warn!(
            "[WARN] Token Discorda znajduje sie w config.toml. Przenies go do zmiennej srodowiskowej DISCORD_TOKEN i usun z pliku konfiguracyjnego."
        );
        return token.trim().to_string();
    }
    String::new()
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn spawn_gateway_metrics() {
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    loop {
        interval.tick().await;
        let _ = crate::systems::scheduler::run("gateway_metrics", "schedule", async {
            let latency = runtime::context().and_then(|ctx| ctx.runner_info.read().latency);
            if let Some(latency) = latency {
                metrics::metrics()
                    .gateway_ping_us
                    .store(latency.as_micros() as u64, Ordering::Relaxed);
            }
            Ok(())
        })
        .await;
    }
}

#[tokio::main]
async fn main() {
    let boot_start = Instant::now();
    logging::init();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--bench") {
        let soak_seconds = args
            .windows(2)
            .find(|pair| pair[0] == "--bench-seconds")
            .and_then(|pair| pair[1].parse::<u64>().ok())
            .unwrap_or(15)
            .min(3_600);
        let bench_dir =
            std::env::temp_dir().join(format!("pookierust-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bench_dir);
        extract_defaults(&bench_dir);
        let _ = init_state(bench_dir.clone());
        let report = bench::run(soak_seconds).await;
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string())
        );
        let _ = std::fs::remove_dir_all(&bench_dir);
        return;
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let data_dir = parse_data_dir();
    extract_defaults(&data_dir);
    let state = init_state(data_dir);
    let settings = state.settings_shared();
    logging::set_level(&settings.log_level);
    tracing::info!("[PookieChan] Start wersji 1.0 (Rust)");
    tracing::info!(
        "[Config] Zaladowano konfiguracje z {}",
        state.config.path().display()
    );
    for issue in settings.validate() {
        tracing::warn!("[Config] {issue}");
    }
    let recovery = crate::storage::integrity::run_startup_recovery();
    tracing::info!(
        "[Recovery] Wygaszone karty: {}, czas: {} ms",
        recovery
            .get("expiredRolls")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        recovery
            .get("durationMs")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
    );

    COMMANDS.get_or_init(|| Arc::new(CommandManager::new()));
    EVENTS.get_or_init(|| Arc::new(EventManager::new()));
    MODULES.get_or_init(|| Arc::new(ModuleManager::new()));
    crate::systems::scheduler::init();
    tracing::info!(
        "[Init] Komendy: {}, eventy: {}, moduly: {}",
        command_manager().count(),
        event_manager().count(),
        module_manager().names().len()
    );

    let token = token_from_env_or_config();
    if token.is_empty() {
        tracing::error!(
            "[ERROR] Brak tokenu Discorda. Ustaw zmienna srodowiskowa DISCORD_TOKEN (lub POOKIE_DISCORD_TOKEN)."
        );
        std::process::exit(1);
    }

    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MESSAGE_REACTIONS
        | GatewayIntents::GUILD_INVITES;

    let token: Token = match token.parse() {
        Ok(token) => token,
        Err(err) => {
            tracing::error!("[ERROR] Nieprawidlowy format tokenu Discorda: {err:?}");
            std::process::exit(1);
        }
    };

    let mut cache_settings = serenity::cache::Settings::default();
    cache_settings.max_messages = 0;
    let mut client = match Client::builder(token, intents)
        .cache_settings(cache_settings)
        .event_handler(Arc::new(BotEventHandler))
        .activity(ActivityData::watching(settings.bot_status()))
        .await
    {
        Ok(client) => client,
        Err(err) => {
            tracing::error!("[ERROR] Nie udalo sie utworzyc klienta: {err}");
            std::process::exit(1);
        }
    };
    let shutdown = client.shard_manager.get_shutdown_trigger();

    let modules = module_manager().clone();
    modules.start_all().await;
    crate::systems::anime_pool::start_background();
    tracing::info!("[Modules] Moduly uruchomione.");
    let save_loop = start_save_loop(modules.clone());
    tokio::spawn(spawn_gateway_metrics());
    tracing::info!(
        "[Init] Start zakonczony w {} ms",
        boot_start.elapsed().as_millis()
    );

    let start = client.start();
    tokio::pin!(start);
    let result = tokio::select! {
        result = &mut start => Some(result),
        _ = shutdown_signal() => {
            tracing::info!("[Shutdown] Otrzymano sygnal zakonczenia - zamykam bota.");
            let _ = shutdown();
            match tokio::time::timeout(Duration::from_secs(10), &mut start).await {
                Ok(result) => Some(result),
                Err(_) => {
                    tracing::warn!("[Shutdown] Przekroczono czas zamykania klienta Discord.");
                    None
                }
            }
        }
    };
    if let Some(Err(err)) = result {
        tracing::error!("[Shutdown] Klient zatrzymany z bledem: {err}");
    }
    SHUTTING_DOWN.store(true, Ordering::Release);
    let drain_interactions = async {
        if let Ok(permits) = Arc::clone(interaction_semaphore())
            .acquire_many_owned(256)
            .await
        {
            drop(permits);
        }
    };
    if tokio::time::timeout(Duration::from_secs(10), drain_interactions)
        .await
        .is_err()
    {
        tracing::warn!("[Shutdown] Przekroczono czas oczekiwania na zakonczenie interakcji.");
    }

    save_loop.abort();
    let _ = save_loop.await;
    if tokio::time::timeout(Duration::from_secs(15), modules.save_all())
        .await
        .is_err()
    {
        tracing::warn!("[Shutdown] Przekroczono czas zapisu modulow.");
    }
    if tokio::time::timeout(Duration::from_secs(10), modules.stop_all())
        .await
        .is_err()
    {
        tracing::warn!("[Shutdown] Przekroczono czas zatrzymywania modulow.");
    }
    let save_result = tokio::task::spawn_blocking(move || {
        if let Some(state) = state::try_state() {
            state.save_all();
        }
    });
    if tokio::time::timeout(Duration::from_secs(30), save_result)
        .await
        .is_err()
    {
        tracing::warn!("[Shutdown] Przekroczono czas zapisu danych.");
    }
    if let Some(service) = logs::service::try_service()
        && tokio::time::timeout(Duration::from_secs(15), service.shutdown())
            .await
            .is_err()
    {
        tracing::warn!("[Shutdown] Przekroczono czas zamykania dziennika wiadomosci.");
    }
    if state::try_state().is_some() {
        tracing::info!("[PookieChan] Zapisano dane i zatrzymano bota.");
    }
}

impl config::Settings {
    pub fn bot_status(&self) -> String {
        let value = state::state().config.get_string("bot.status", "");
        if value.trim().is_empty() {
            config::BOT_NAME.to_string()
        } else {
            value
        }
    }
}
