use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use arc_swap::ArcSwap;

use serde_json::Value;

use crate::config::{ConfigFile, Settings};
use crate::models::*;
use crate::storage::json::JsonData;
use crate::storage::{
    AnalyticsData, AnimeData, CoinflipStats, LevelData, MemberEventData, QuestionData,
    WeeklyRanking,
};

pub struct AppState {
    pub data_dir: PathBuf,
    pub config: ConfigFile,
    pub settings: ArcSwap<Settings>,
    pub levels: LevelData,
    pub weekly: WeeklyRanking,
    pub coinflip: CoinflipStats,
    pub analytics: AnalyticsData,
    pub member_events: MemberEventData,
    pub questions: QuestionData,
    pub anime: AnimeData,
    pub quiz: JsonData<QuizMap>,
    pub suggestions: JsonData<SuggestionMap>,
    pub polls: JsonData<PollMap>,
    pub giveaways: JsonData<GiveawayMap>,
    pub giveaway_history: JsonData<GiveawayHistoryMap>,
    pub broadcasts: JsonData<BroadcastMap>,
    pub warnings: JsonData<WarningMap>,
    pub postacie: JsonData<PostacMap>,
    pub temp_voice: JsonData<Vec<i64>>,
    pub invites: JsonData<InviteStored>,
    pub custom_commands: JsonData<CustomCommandState>,
    pub command_config: JsonData<Value>,
    pub module_config: JsonData<Value>,
    pub message_templates: JsonData<Value>,
    pub automod: JsonData<AutoModState>,
    pub workflows: JsonData<WorkflowState>,
    pub server_backups: JsonData<BackupState>,
    pub errors: JsonData<ErrorState>,
    pub job_state: JsonData<JobState>,
    pub web_notifications: JsonData<Value>,
    pub web_alerts: JsonData<Value>,
    pub web_preferences: JsonData<Value>,
    pub web_audit: JsonData<Value>,
    pub http_client: RwLock<Option<reqwest::Client>>,
    pub quiz_sessions: RwLock<HashMap<u64, crate::states::QuizSession>>,
    pub giveaway_active: RwLock<HashSet<String>>,
}

static STATE: OnceLock<AppState> = OnceLock::new();

pub fn init_state(data_dir: PathBuf) -> &'static AppState {
    STATE.get_or_init(|| build_state(data_dir))
}

pub fn state() -> &'static AppState {
    STATE
        .get()
        .expect("stan aplikacji nie zostal zainicjalizowany")
}

pub fn try_state() -> Option<&'static AppState> {
    STATE.get()
}

impl AppState {
    pub fn settings(&self) -> Settings {
        self.settings.load().as_ref().clone()
    }

    pub fn settings_shared(&self) -> Arc<Settings> {
        self.settings.load_full()
    }

    pub fn reload_settings(&self) {
        let cfg = ConfigFile::new(self.data_dir.join(crate::config::CONFIG_FILE_NAME));
        let settings = Settings::load(&cfg);
        for issue in settings.validate() {
            tracing::warn!("[Config] {issue}");
        }
        self.settings.store(Arc::new(settings));
        cfg.save();
    }

    pub fn save_config(&self) {
        self.config.save();
    }

    pub fn save_all(&self) {
        let started = std::time::Instant::now();
        self.levels.save();
        self.weekly.save();
        self.coinflip.save();
        self.analytics.save();
        self.member_events.save();
        self.questions.save();
        self.anime.save();
        self.quiz.save();
        self.suggestions.save();
        self.polls.save();
        self.giveaways.save();
        self.giveaway_history.save();
        self.broadcasts.save();
        self.warnings.save();
        self.postacie.save();
        self.temp_voice.save();
        self.invites.save();
        self.custom_commands.save();
        self.command_config.save();
        self.module_config.save();
        self.message_templates.save();
        self.automod.save();
        self.workflows.save();
        self.server_backups.save();
        self.errors.save();
        self.job_state.save();
        self.web_notifications.save();
        self.web_alerts.save();
        self.web_preferences.save();
        self.web_audit.save();
        let elapsed = started.elapsed();
        let metrics = crate::metrics::metrics();
        metrics.disk_save.record(elapsed);
        metrics.last_save_ms.store(
            elapsed.as_millis() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
        metrics.last_save_at.store(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

fn build_state(data_dir: PathBuf) -> AppState {
    if let Err(err) = crate::storage::collection::init(&data_dir) {
        tracing::error!("[Collection] Nie udało się zainicjalizować bazy kolekcji: {err}");
    }
    if let Err(err) = crate::storage::economy::init() {
        tracing::error!("[Economy] Nie udało się zainicjalizować ekonomii: {err}");
    }
    if let Err(err) = crate::storage::progression::init() {
        tracing::error!("[Progression] Nie udało się zainicjalizować progression: {err}");
    }
    let config = ConfigFile::new(data_dir.join(crate::config::CONFIG_FILE_NAME));
    if !config.path().exists() {
        config.save();
    }
    let settings = Settings::load(&config);
    let levels = LevelData::new(data_dir.clone());
    let weekly = WeeklyRanking::new(data_dir.clone());
    let coinflip = CoinflipStats::new(data_dir.clone());
    let analytics = AnalyticsData::new(data_dir.clone());
    let member_events = MemberEventData::new(data_dir.clone());
    let questions = QuestionData::new(data_dir.clone());
    let anime = AnimeData::new(data_dir.clone());

    levels.load();
    weekly.load();
    coinflip.load();
    analytics.load();
    member_events.load();
    questions.load();
    anime.load();

    let state = AppState {
        quiz: JsonData::new(data_dir.join("quiz.json")),
        suggestions: JsonData::new(data_dir.join("suggestions.json")),
        polls: JsonData::new(data_dir.join("polls.json")),
        giveaways: JsonData::new(data_dir.join("giveaways.json")),
        giveaway_history: JsonData::new(data_dir.join("giveaway-history.json")),
        broadcasts: JsonData::new(data_dir.join("broadcasts.json")),
        warnings: JsonData::new(data_dir.join("warnings.json")),
        postacie: JsonData::new(data_dir.join("postacie.json")),
        temp_voice: JsonData::new(data_dir.join("temp-voice.json")),
        invites: JsonData::new(data_dir.join("invites.json")),
        custom_commands: JsonData::new(data_dir.join("custom-commands.json")),
        command_config: JsonData::new(data_dir.join("command-config.json")),
        module_config: JsonData::new(data_dir.join("module-config.json")),
        message_templates: JsonData::new(data_dir.join("message-templates.json")),
        automod: JsonData::new(data_dir.join("automod.json")),
        workflows: JsonData::new(data_dir.join("workflows.json")),
        server_backups: JsonData::new(data_dir.join("web-server-backups.json")),
        errors: JsonData::new(data_dir.join("web-errors.json")),
        job_state: JsonData::new(data_dir.join("web-jobs.json")),
        web_notifications: JsonData::new(data_dir.join("web-notifications.json")),
        web_alerts: JsonData::new(data_dir.join("web-alerts.json")),
        web_preferences: JsonData::new(data_dir.join("web-preferences.json")),
        web_audit: JsonData::new(data_dir.join("web-audit.json")),
        http_client: RwLock::new(None),
        quiz_sessions: RwLock::new(HashMap::new()),
        giveaway_active: RwLock::new(HashSet::new()),
        data_dir,
        config,
        settings: ArcSwap::from_pointee(settings),
        levels,
        weekly,
        coinflip,
        analytics,
        member_events,
        questions,
        anime,
    };
    state.quiz.load();
    state.suggestions.load();
    state.polls.load();
    state.giveaways.load();
    state.giveaway_history.load();
    state.broadcasts.load();
    state.warnings.load();
    state.postacie.load();
    state.temp_voice.load();
    state.invites.load();
    state.custom_commands.load();
    state.command_config.load();
    state.module_config.load();
    state.message_templates.load();
    state.automod.load();
    state.workflows.load();
    state.server_backups.load();
    state.errors.load();
    state.job_state.load();
    state.web_notifications.load();
    state.web_alerts.load();
    state.web_preferences.load();
    state.web_audit.load();
    state
}
