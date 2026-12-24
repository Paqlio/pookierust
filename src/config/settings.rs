use serde::{Deserialize, Serialize};

use super::ConfigFile;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub ticket_category: String,
    pub ticket_channel: String,
    pub support_role: String,
    pub ticket_close_countdown_seconds: i32,
    pub ticket_max_archive_messages: i32,
    pub ban_channel: String,
    pub report_channel: String,
    pub welcome_channel: String,
    pub welcome_chat_channel: String,
    pub roles_channel: String,
    pub intro_channel: String,
    pub rules_channel: String,
    pub voice_counter: String,
    pub voice_counter_format: String,
    pub welcome_chat_message: String,
    pub welcome_card_intro: String,
    pub welcome_card_start: String,
    pub verify_role: String,
    pub auto_role: String,
    pub log_channel: String,
    pub question_channel: String,
    pub question_role: String,
    pub question_hour: i32,
    pub question_minute: i32,
    pub level_up_channel: String,
    pub voice_min_members: i64,
    pub level_text_xp: i64,
    pub level_voice_xp: i64,
    pub level_cooldown_seconds: i64,
    pub voice_hub: String,
    pub weekly_role: String,
    pub weekly_channel: String,
    pub mod_log_channel: String,
    pub warn_limit: i32,
    pub message_log_delete_channel: String,
    pub message_log_edit_channel: String,
    pub message_log_bulk_channel: String,
    pub message_log_excluded_channels: Vec<String>,
    pub message_log_excluded_categories: Vec<String>,
    pub message_log_excluded_roles: Vec<String>,
    pub message_log_bots: bool,
    pub message_log_webhooks: bool,
    pub message_log_attachments: bool,
    pub message_log_max_file_mb: i32,
    pub message_log_max_archive_mb: i32,
    pub message_log_retention_days: i32,
    pub message_log_attachment_retention_days: i32,
    pub message_log_max_versions: i32,
    pub message_log_archive_roles: Vec<String>,
    pub anime_channel: String,
    pub anime_hour: i32,
    pub anime_minute: i32,
    pub invite_log_channel: String,
    pub invite_reward_role: String,
    pub invite_reward_threshold: i32,
    pub invite_xp: i64,
    pub wrapped_enabled: bool,
    pub wrapped_channel: String,
    pub wrapped_timezone: String,
    pub wrapped_weekly_enabled: bool,
    pub wrapped_weekly_day: String,
    pub wrapped_weekly_hour: i32,
    pub wrapped_weekly_minute: i32,
    pub wrapped_monthly_enabled: bool,
    pub wrapped_monthly_day: i32,
    pub wrapped_monthly_hour: i32,
    pub wrapped_monthly_minute: i32,
    pub wrapped_yearly_enabled: bool,
    pub wrapped_yearly_hour: i32,
    pub wrapped_yearly_minute: i32,
    pub wrapped_track_messages: bool,
    pub wrapped_track_voice: bool,
    pub wrapped_track_reactions: bool,
    pub wrapped_track_attachments: bool,
    pub wrapped_track_joins: bool,
    pub wrapped_track_leaves: bool,
    pub wrapped_track_leveling: bool,
    pub wrapped_track_entertainment: bool,
    pub wrapped_ignored_channels: Vec<String>,
    pub wrapped_ignored_roles: Vec<String>,
    pub wrapped_daily_retention: i32,
    pub wrapped_hourly_retention: i32,
    pub wrapped_save_interval: i32,
    pub wrapped_render_cache_seconds: i32,
    pub wrapped_max_renders: i32,
    pub wrapped_max_queued: i32,
    pub wrapped_interactive_max_sessions: i32,
    pub wrapped_interactive_session_ttl_seconds: i32,
    pub wrapped_allow_other_user: bool,
    pub wrapped_allow_opt_out: bool,
    pub wrapped_exclude_private: bool,
    pub web_enabled: bool,
    pub deploy_env: String,
    pub staging_guild_id: String,
    pub web_allowed_guilds: Vec<String>,
    pub web_trust_proxy: bool,
    pub web_hsts: bool,
    pub web_host: String,
    pub web_port: i32,
    pub web_public_url: String,
    pub web_client_id: String,
    pub web_client_secret: String,
    pub web_redirect_uri: String,
    pub web_auth_mode: String,
    pub web_auth_password: String,
    pub web_auth_user_id: String,
    pub brand_primary: String,
    pub brand_success: String,
    pub brand_warning: String,
    pub brand_danger: String,
    pub brand_muted: String,
    pub brand_name: String,
    pub brand_footer: String,
    pub web_session_hours: i32,
    pub web_secure_cookies: bool,
    pub web_allowed_origins: Vec<String>,
    pub web_rate_limit: i32,
    pub web_max_upload_mb: i32,
    pub web_analytics_cache_seconds: i32,
    pub web_audit_enabled: bool,
    pub web_audit_retention_days: i32,
    pub log_level: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ticket_category: "1568626133363327067".into(),
            ticket_channel: "1568626187016601630".into(),
            support_role: "1388111975657111642".into(),
            ticket_close_countdown_seconds: 5,
            ticket_max_archive_messages: 2000,
            ban_channel: String::new(),
            report_channel: String::new(),
            welcome_channel: "1496571271599882372".into(),
            welcome_chat_channel: "1490454250894004376".into(),
            roles_channel: "1496571876837687462".into(),
            intro_channel: "1568759378419515392".into(),
            rules_channel: "1496571876837687462".into(),
            voice_counter: "1568625172972568667".into(),
            voice_counter_format: "Osoby: {count}".into(),
            welcome_chat_message: "Hej {user.mention}! Milo, ze jestes z nami!".into(),
            welcome_card_intro: "## Czesc, {user.mention}!\nCieszymy sie, ze dolaczasz do naszej spolecznosci.\nRozgosc sie i baw sie dobrze!".into(),
            welcome_card_start: "Dopiero do nas dolaczasz?\nZanim rozgoscisz sie w **Silly Kawiarence**, poznaj kilka podstawowych rzeczy!\n\n**Regulamin**\n-# Zapoznaj sie z zasadami naszej spolecznosci.\n\n**Personalizacja**\n-# Wybierz role, zainteresowania i kolor swojego nicku.\n\n**Przedstaw sie**\n-# Napisz kilka slow o sobie i poznaj innych!".into(),
            verify_role: "1495723874564964432".into(),
            auto_role: "1380000000000000000".into(),
            log_channel: "1568626239030169620".into(),
            question_channel: "1568760068436922489".into(),
            question_role: "1569822123244003328".into(),
            question_hour: 12,
            question_minute: 0,
            level_up_channel: String::new(),
            voice_min_members: 1,
            level_text_xp: 4,
            level_voice_xp: 4,
            level_cooldown_seconds: 30,
            voice_hub: "1569873703347687565".into(),
            weekly_role: String::new(),
            weekly_channel: String::new(),
            mod_log_channel: String::new(),
            warn_limit: 3,
            message_log_delete_channel: String::new(),
            message_log_edit_channel: String::new(),
            message_log_bulk_channel: String::new(),
            message_log_excluded_channels: Vec::new(),
            message_log_excluded_categories: Vec::new(),
            message_log_excluded_roles: Vec::new(),
            message_log_bots: false,
            message_log_webhooks: true,
            message_log_attachments: true,
            message_log_max_file_mb: 25,
            message_log_max_archive_mb: 5120,
            message_log_retention_days: 30,
            message_log_attachment_retention_days: 7,
            message_log_max_versions: 20,
            message_log_archive_roles: Vec::new(),
            anime_channel: "1568762647174979684".into(),
            anime_hour: 9,
            anime_minute: 0,
            invite_log_channel: String::new(),
            invite_reward_role: String::new(),
            invite_reward_threshold: 5,
            invite_xp: 100,
            wrapped_enabled: true,
            wrapped_channel: String::new(),
            wrapped_timezone: "Europe/Warsaw".into(),
            wrapped_weekly_enabled: true,
            wrapped_weekly_day: "MONDAY".into(),
            wrapped_weekly_hour: 12,
            wrapped_weekly_minute: 0,
            wrapped_monthly_enabled: true,
            wrapped_monthly_day: 1,
            wrapped_monthly_hour: 12,
            wrapped_monthly_minute: 0,
            wrapped_yearly_enabled: true,
            wrapped_yearly_hour: 12,
            wrapped_yearly_minute: 0,
            wrapped_track_messages: true,
            wrapped_track_voice: true,
            wrapped_track_reactions: true,
            wrapped_track_attachments: true,
            wrapped_track_joins: true,
            wrapped_track_leaves: true,
            wrapped_track_leveling: true,
            wrapped_track_entertainment: true,
            wrapped_ignored_channels: Vec::new(),
            wrapped_ignored_roles: Vec::new(),
            wrapped_daily_retention: 400,
            wrapped_hourly_retention: 90,
            wrapped_save_interval: 60,
            wrapped_render_cache_seconds: 300,
            wrapped_max_renders: 2,
            wrapped_max_queued: 32,
            wrapped_interactive_max_sessions: 32,
            wrapped_interactive_session_ttl_seconds: 900,
            wrapped_allow_other_user: true,
            wrapped_allow_opt_out: true,
            wrapped_exclude_private: true,
            web_enabled: true,
            deploy_env: "production".into(),
            staging_guild_id: String::new(),
            web_allowed_guilds: Vec::new(),
            web_trust_proxy: false,
            web_hsts: true,
            web_host: "127.0.0.1".into(),
            web_port: 8085,
            web_public_url: "http://localhost:8085".into(),
            web_client_id: String::new(),
            web_client_secret: String::new(),
            web_redirect_uri: "http://localhost:8085/api/v1/auth/callback".into(),
            web_auth_mode: "oauth".into(),
            web_auth_password: String::new(),
            web_auth_user_id: String::new(),
            brand_primary: "#EE266F".into(),
            brand_success: "#2F7D57".into(),
            brand_warning: "#B07D2B".into(),
            brand_danger: "#A24444".into(),
            brand_muted: "#4B5563".into(),
            brand_name: "Pookie-chan".into(),
            brand_footer: "Silly Kawiarenka".into(),
            web_session_hours: 24,
            web_secure_cookies: false,
            web_allowed_origins: vec![
                "http://localhost:5173".into(),
                "http://localhost:8085".into(),
            ],
            web_rate_limit: 120,
            web_max_upload_mb: 10,
            web_analytics_cache_seconds: 60,
            web_audit_enabled: true,
            web_audit_retention_days: 365,
            log_level: "info".into(),
        }
    }
}

const NAME: &str = "sɪʟʟʏ ᴋᴀᴡɪᴀʀᴇɴᴋᴀ";

pub fn brand_display_name(settings: &Settings) -> &str {
    if settings.brand_name.trim().is_empty() {
        NAME
    } else {
        &settings.brand_name
    }
}

fn valid_id(value: &str) -> bool {
    let len = value.len();
    (15..=19).contains(&len) && value.bytes().all(|b| b.is_ascii_digit())
}

fn read_id(cfg: &ConfigFile, path: &str, fallback: &str, required: bool) -> String {
    let value = cfg.get_string(path, fallback);
    let trimmed = value.trim();
    if trimmed.is_empty() {
        if required {
            tracing::warn!("[WARN] Brak wymaganego ID w konfiguracji: {path}");
        }
        return String::new();
    }
    if !valid_id(trimmed) {
        tracing::warn!(
            "[WARN] Nieprawidlowe ID w {path}: '{trimmed}' (oczekiwano 15-19 cyfr). Uzywam pustej wartosci."
        );
        return String::new();
    }
    trimmed.to_string()
}

fn read_i32_range(cfg: &ConfigFile, path: &str, fallback: i32, min: i32, max: i32) -> i32 {
    let value = cfg.get_i32(path, fallback);
    if value < min || value > max {
        tracing::warn!(
            "[WARN] Konfiguracja {path} = {value} jest poza zakresem {min}-{max}, uzywam {fallback}."
        );
        fallback
    } else {
        value
    }
}

fn read_positive_i64(cfg: &ConfigFile, path: &str, fallback: i64) -> i64 {
    let value = cfg.get_i64(path, fallback);
    if value < 1 {
        tracing::warn!("[WARN] Konfiguracja {path} = {value} musi byc >= 1, uzywam {fallback}.");
        fallback
    } else {
        value
    }
}

fn read_non_negative_i64(cfg: &ConfigFile, path: &str, fallback: i64) -> i64 {
    let value = cfg.get_i64(path, fallback);
    if value < 0 {
        tracing::warn!(
            "[WARN] Konfiguracja {path} = {value} nie moze byc ujemna, uzywam {fallback}."
        );
        fallback
    } else {
        value
    }
}

fn parse_time(value: &str, default_hour: i32, default_minute: i32) -> (i32, i32) {
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() != 2 {
        return (default_hour, default_minute);
    }
    let Ok(hour) = parts[0].trim().parse::<i32>() else {
        return (default_hour, default_minute);
    };
    let Ok(minute) = parts[1].trim().parse::<i32>() else {
        return (default_hour, default_minute);
    };
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return (default_hour, default_minute);
    }
    (hour, minute)
}

fn first_non_blank(values: &[Option<String>]) -> String {
    for value in values.iter().flatten() {
        if !value.trim().is_empty() {
            return value.trim().to_string();
        }
    }
    String::new()
}

fn env_non_blank(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn parse_env_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_env_port(value: &str) -> Option<i32> {
    value
        .trim()
        .parse::<i32>()
        .ok()
        .filter(|port| (1..=65535).contains(port))
}

fn trim_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn is_local_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://localhost")
        || lower.starts_with("http://127.0.0.1")
        || lower.starts_with("https://localhost")
        || lower.starts_with("https://127.0.0.1")
}

fn oauth_callback(public_url: &str) -> String {
    format!("{}/api/v1/auth/callback", trim_url(public_url))
}

impl Settings {
    pub fn load(cfg: &ConfigFile) -> Self {
        let mut s = Self::default();
        s.ticket_category = read_id(cfg, "discord.tickets.category", &s.ticket_category, true);
        s.ticket_channel = read_id(cfg, "discord.channels.ticket", &s.ticket_channel, true);
        s.support_role = read_id(cfg, "discord.tickets.support-role", &s.support_role, true);
        s.ticket_close_countdown_seconds = read_i32_range(
            cfg,
            "discord.tickets.close-countdown-seconds",
            s.ticket_close_countdown_seconds,
            1,
            120,
        )
        .clamp(1, 120);
        s.ticket_max_archive_messages = read_i32_range(
            cfg,
            "discord.tickets.max-archive-messages",
            s.ticket_max_archive_messages,
            100,
            10_000,
        )
        .clamp(100, 10_000);
        s.ban_channel = read_id(cfg, "discord.channels.ban", &s.ban_channel, false);
        s.report_channel = read_id(cfg, "discord.channels.report", &s.report_channel, false);
        s.welcome_channel = read_id(cfg, "discord.channels.welcome", &s.welcome_channel, true);
        s.rules_channel = read_id(cfg, "discord.channels.rules", &s.rules_channel, true);
        s.welcome_chat_channel = read_id(
            cfg,
            "discord.channels.welcome-chat",
            &s.welcome_chat_channel,
            false,
        );
        s.roles_channel = read_id(cfg, "discord.channels.roles", &s.roles_channel, false);
        s.intro_channel = read_id(cfg, "discord.channels.intro", &s.intro_channel, false);
        s.welcome_chat_message =
            cfg.get_string("discord.welcome.chat-message", &s.welcome_chat_message);
        s.welcome_card_intro = cfg.get_string("discord.welcome.card-intro", &s.welcome_card_intro);
        s.welcome_card_start = cfg.get_string("discord.welcome.card-start", &s.welcome_card_start);
        s.voice_counter_format =
            cfg.get_string("discord.welcome.counter-format", &s.voice_counter_format);
        s.voice_counter = read_id(
            cfg,
            "discord.channels.voice-counter",
            &s.voice_counter,
            false,
        );
        s.verify_role = read_id(cfg, "bot.verify-role", &s.verify_role, true);
        s.auto_role = read_id(cfg, "discord.auto-role", &s.auto_role, false);
        s.log_channel = read_id(cfg, "bot.log-channel", &s.log_channel, false);

        s.question_channel = read_id(cfg, "discord.questions.channel", &s.question_channel, true);
        s.question_role = read_id(cfg, "discord.questions.ping-role", &s.question_role, false);
        s.question_hour = read_i32_range(cfg, "discord.questions.hour", s.question_hour, 0, 23);
        s.question_minute =
            read_i32_range(cfg, "discord.questions.minute", s.question_minute, 0, 59);

        s.level_up_channel = read_id(
            cfg,
            "discord.leveling.level-up-channel",
            &s.level_up_channel,
            false,
        );
        s.voice_min_members = read_i32_range(
            cfg,
            "discord.leveling.voice-min-members",
            s.voice_min_members as i32,
            1,
            100,
        )
        .max(1) as i64;
        s.level_text_xp = read_positive_i64(cfg, "discord.leveling.text-xp", s.level_text_xp);
        s.level_voice_xp = read_positive_i64(cfg, "discord.leveling.voice-xp", s.level_voice_xp);
        s.level_cooldown_seconds = read_non_negative_i64(
            cfg,
            "discord.leveling.text-cooldown-seconds",
            s.level_cooldown_seconds,
        );
        s.weekly_role = read_id(cfg, "discord.leveling.weekly-role", &s.weekly_role, false);
        s.weekly_channel = read_id(
            cfg,
            "discord.leveling.weekly-channel",
            &s.weekly_channel,
            false,
        );

        s.voice_hub = read_id(cfg, "discord.voice.hub-channel", &s.voice_hub, true);

        s.mod_log_channel = read_id(
            cfg,
            "discord.moderation.log-channel",
            &s.mod_log_channel,
            false,
        );
        s.warn_limit =
            read_i32_range(cfg, "discord.moderation.warn-limit", s.warn_limit, 1, 100).max(1);

        s.message_log_delete_channel = read_id(
            cfg,
            "message-logs.channels.delete",
            &s.mod_log_channel,
            false,
        );
        s.message_log_edit_channel =
            read_id(cfg, "message-logs.channels.edit", &s.mod_log_channel, false);
        s.message_log_bulk_channel =
            read_id(cfg, "message-logs.channels.bulk", &s.mod_log_channel, false);
        s.message_log_excluded_channels = cfg.get_string_list("message-logs.excluded.channels");
        s.message_log_excluded_categories = cfg.get_string_list("message-logs.excluded.categories");
        s.message_log_excluded_roles = cfg.get_string_list("message-logs.excluded.roles");
        s.message_log_bots = cfg.get_bool("message-logs.log-bots", false);
        s.message_log_webhooks = cfg.get_bool("message-logs.log-webhooks", true);
        s.message_log_attachments = cfg.get_bool("message-logs.log-attachments", true);
        s.message_log_max_file_mb = read_i32_range(
            cfg,
            "message-logs.max-file-mb",
            s.message_log_max_file_mb,
            1,
            500,
        );
        s.message_log_max_archive_mb = read_i32_range(
            cfg,
            "message-logs.max-archive-mb",
            s.message_log_max_archive_mb,
            64,
            102400,
        );
        s.message_log_retention_days = read_i32_range(
            cfg,
            "message-logs.retention-days",
            s.message_log_retention_days,
            1,
            3650,
        );
        s.message_log_attachment_retention_days = read_i32_range(
            cfg,
            "message-logs.attachment-retention-days",
            s.message_log_attachment_retention_days,
            1,
            3650,
        );
        s.message_log_max_versions = read_i32_range(
            cfg,
            "message-logs.max-versions",
            s.message_log_max_versions,
            1,
            100,
        );
        s.message_log_archive_roles = cfg.get_string_list("message-logs.archive-roles");

        s.anime_channel = read_id(cfg, "discord.anime.channel", &s.anime_channel, true);
        s.anime_hour = read_i32_range(cfg, "discord.anime.hour", s.anime_hour, 0, 23);
        s.anime_minute = read_i32_range(cfg, "discord.anime.minute", s.anime_minute, 0, 59);

        s.invite_log_channel = read_id(
            cfg,
            "discord.invites.log-channel",
            &s.invite_log_channel,
            false,
        );
        s.invite_reward_role = read_id(
            cfg,
            "discord.invites.reward-role",
            &s.invite_reward_role,
            false,
        );
        s.invite_reward_threshold = read_i32_range(
            cfg,
            "discord.invites.reward-threshold",
            s.invite_reward_threshold,
            1,
            1000,
        )
        .max(1);
        s.invite_xp = read_positive_i64(cfg, "discord.invites.xp-per-invite", s.invite_xp);

        s.wrapped_enabled = cfg.get_bool("wrapped.enabled", s.wrapped_enabled);
        s.wrapped_channel = read_id(cfg, "wrapped.channel-id", &s.wrapped_channel, false);
        s.wrapped_timezone = cfg.get_string("wrapped.timezone", &s.wrapped_timezone);
        s.wrapped_weekly_enabled = cfg.get_bool("wrapped.weekly.enabled", s.wrapped_weekly_enabled);
        s.wrapped_weekly_day = cfg
            .get_string("wrapped.weekly.day", &s.wrapped_weekly_day)
            .to_uppercase();
        let (hour, minute) = parse_time(
            &cfg.get_string("wrapped.weekly.time", "12:00"),
            s.wrapped_weekly_hour,
            s.wrapped_weekly_minute,
        );
        s.wrapped_weekly_hour = hour;
        s.wrapped_weekly_minute = minute;
        s.wrapped_monthly_enabled =
            cfg.get_bool("wrapped.monthly.enabled", s.wrapped_monthly_enabled);
        s.wrapped_monthly_day =
            read_i32_range(cfg, "wrapped.monthly.day", s.wrapped_monthly_day, 1, 28).clamp(1, 28);
        let (hour, minute) = parse_time(
            &cfg.get_string("wrapped.monthly.time", "12:00"),
            s.wrapped_monthly_hour,
            s.wrapped_monthly_minute,
        );
        s.wrapped_monthly_hour = hour;
        s.wrapped_monthly_minute = minute;
        s.wrapped_yearly_enabled = cfg.get_bool("wrapped.yearly.enabled", s.wrapped_yearly_enabled);
        let (hour, minute) = parse_time(
            &cfg.get_string("wrapped.yearly.time", "12:00"),
            s.wrapped_yearly_hour,
            s.wrapped_yearly_minute,
        );
        s.wrapped_yearly_hour = hour;
        s.wrapped_yearly_minute = minute;
        s.wrapped_track_messages =
            cfg.get_bool("wrapped.tracking.messages", s.wrapped_track_messages);
        s.wrapped_track_voice = cfg.get_bool("wrapped.tracking.voice", s.wrapped_track_voice);
        s.wrapped_track_reactions =
            cfg.get_bool("wrapped.tracking.reactions", s.wrapped_track_reactions);
        s.wrapped_track_attachments =
            cfg.get_bool("wrapped.tracking.attachments", s.wrapped_track_attachments);
        s.wrapped_track_joins = cfg.get_bool("wrapped.tracking.joins", s.wrapped_track_joins);
        s.wrapped_track_leaves = cfg.get_bool("wrapped.tracking.leaves", s.wrapped_track_leaves);
        s.wrapped_track_leveling =
            cfg.get_bool("wrapped.tracking.leveling", s.wrapped_track_leveling);
        s.wrapped_track_entertainment = cfg.get_bool(
            "wrapped.tracking.entertainment",
            s.wrapped_track_entertainment,
        );
        s.wrapped_ignored_channels = cfg.get_string_list("wrapped.tracking.ignored-channels");
        s.wrapped_ignored_roles = cfg.get_string_list("wrapped.tracking.ignored-roles");
        s.wrapped_daily_retention = read_i32_range(
            cfg,
            "wrapped.storage.daily-retention-days",
            s.wrapped_daily_retention,
            30,
            3650,
        )
        .max(30);
        s.wrapped_hourly_retention = read_i32_range(
            cfg,
            "wrapped.storage.hourly-retention-days",
            s.wrapped_hourly_retention,
            7,
            365,
        )
        .max(7);
        s.wrapped_save_interval = read_i32_range(
            cfg,
            "wrapped.storage.save-interval-seconds",
            s.wrapped_save_interval,
            30,
            3600,
        )
        .max(30);
        s.wrapped_render_cache_seconds = read_i32_range(
            cfg,
            "wrapped.rendering.cache-duration-seconds",
            s.wrapped_render_cache_seconds,
            0,
            3600,
        )
        .max(0);
        s.wrapped_max_renders = read_i32_range(
            cfg,
            "wrapped.rendering.max-concurrent-renders",
            s.wrapped_max_renders,
            1,
            8,
        )
        .clamp(1, 8);
        s.wrapped_max_queued = read_i32_range(
            cfg,
            "wrapped.rendering.max-queued-renders",
            s.wrapped_max_queued,
            1,
            256,
        )
        .clamp(1, 256);
        s.wrapped_interactive_max_sessions = read_i32_range(
            cfg,
            "wrapped.interactive.max-sessions",
            s.wrapped_interactive_max_sessions,
            1,
            256,
        )
        .clamp(1, 256);
        s.wrapped_interactive_session_ttl_seconds = read_i32_range(
            cfg,
            "wrapped.interactive.session-ttl-seconds",
            s.wrapped_interactive_session_ttl_seconds,
            60,
            86_400,
        )
        .clamp(60, 86_400);
        s.wrapped_allow_other_user = cfg.get_bool(
            "wrapped.privacy.allow-other-user-wrapped",
            s.wrapped_allow_other_user,
        );
        s.wrapped_allow_opt_out =
            cfg.get_bool("wrapped.privacy.allow-opt-out", s.wrapped_allow_opt_out);
        s.wrapped_exclude_private = cfg.get_bool(
            "wrapped.privacy.exclude-private-channels",
            s.wrapped_exclude_private,
        );

        s.web_enabled = cfg.get_bool("web.enabled", s.web_enabled);
        s.web_host = cfg.get_string("web.host", &s.web_host);
        s.web_port = read_i32_range(cfg, "web.port", s.web_port, 1, 65535).clamp(1, 65535);
        s.web_public_url = cfg.get_string("web.public-url", &s.web_public_url);
        s.web_client_id = first_non_blank(&[
            std::env::var("DISCORD_CLIENT_ID").ok(),
            Some(cfg.get_string("web.oauth.client-id", &s.web_client_id)),
            Some("778643948113100832".to_string()),
        ]);
        s.web_client_secret = first_non_blank(&[
            std::env::var("DISCORD_CLIENT_SECRET").ok(),
            Some(cfg.get_string("web.oauth.client-secret", &s.web_client_secret)),
        ]);
        s.web_redirect_uri = cfg.get_string("web.oauth.redirect-uri", &s.web_redirect_uri);
        s.web_auth_mode = first_non_blank(&[
            std::env::var("WEB_AUTH_MODE").ok(),
            Some(cfg.get_string("web.auth.mode", &s.web_auth_mode)),
            Some("oauth".to_string()),
        ])
        .to_lowercase();
        s.web_auth_password = first_non_blank(&[
            std::env::var("WEB_PANEL_PASSWORD").ok(),
            Some(cfg.get_string("web.auth.password", &s.web_auth_password)),
        ]);
        s.web_auth_user_id = read_id(cfg, "web.auth.discord-user-id", &s.web_auth_user_id, false);
        s.brand_primary = cfg.get_string("branding.primary-color", &s.brand_primary);
        s.brand_success = cfg.get_string("branding.success-color", &s.brand_success);
        s.brand_warning = cfg.get_string("branding.warning-color", &s.brand_warning);
        s.brand_danger = cfg.get_string("branding.danger-color", &s.brand_danger);
        s.brand_muted = cfg.get_string("branding.muted-color", &s.brand_muted);
        s.brand_name = cfg.get_string("branding.name", &s.brand_name);
        s.brand_footer = cfg.get_string("branding.footer", &s.brand_footer);
        s.web_session_hours = read_i32_range(
            cfg,
            "web.session.duration-hours",
            s.web_session_hours,
            1,
            720,
        )
        .clamp(1, 720);
        s.web_secure_cookies = cfg.get_bool("web.session.secure-cookies", s.web_secure_cookies);
        s.deploy_env = first_non_blank(&[
            std::env::var("POOKIE_ENV").ok(),
            Some(cfg.get_string("deployment.environment", &s.deploy_env)),
            Some("production".to_string()),
        ])
        .to_lowercase();
        let mut allowed_guilds = cfg.get_string_list("deployment.allowed-guilds");
        s.staging_guild_id = cfg
            .get_string("deployment.staging-guild-id", "")
            .trim()
            .to_string();
        if !s.staging_guild_id.is_empty() && !allowed_guilds.contains(&s.staging_guild_id) {
            allowed_guilds.push(s.staging_guild_id.clone());
        }
        s.web_allowed_guilds = allowed_guilds;
        s.web_trust_proxy = cfg.get_bool("web.security.trust-proxy", s.web_trust_proxy);
        s.web_hsts = cfg.get_bool("web.security.hsts", s.web_hsts);
        s.web_allowed_origins = cfg.get_string_list("web.security.allowed-origins");
        if s.web_allowed_origins.is_empty() {
            s.web_allowed_origins = vec![s.web_public_url.clone()];
        }
        s.web_rate_limit = read_i32_range(
            cfg,
            "web.security.rate-limit-per-minute",
            s.web_rate_limit,
            10,
            10000,
        )
        .max(10);
        s.web_max_upload_mb = read_i32_range(
            cfg,
            "web.security.max-upload-size-mb",
            s.web_max_upload_mb,
            1,
            50,
        )
        .clamp(1, 50);
        s.web_analytics_cache_seconds = read_i32_range(
            cfg,
            "web.analytics.cache-duration-seconds",
            s.web_analytics_cache_seconds,
            0,
            3600,
        )
        .max(0);
        s.web_audit_enabled = cfg.get_bool("web.audit.enabled", s.web_audit_enabled);
        s.web_audit_retention_days = read_i32_range(
            cfg,
            "web.audit.retention-days",
            s.web_audit_retention_days,
            1,
            3650,
        )
        .max(1);
        s.log_level = cfg
            .get_string("logging.level", &s.log_level)
            .trim()
            .to_ascii_lowercase();
        if s.log_level.is_empty() {
            s.log_level = "info".into();
        }

        // Pterodactyl / hosting panels expose the allocated port as SERVER_PORT.
        let panel_port = env_non_blank("SERVER_PORT").and_then(|value| parse_env_port(&value));
        if let Some(enabled) = env_non_blank("WEB_ENABLED").and_then(|value| parse_env_bool(&value))
        {
            s.web_enabled = enabled;
        }
        if let Some(host) = env_non_blank("WEB_HOST") {
            s.web_host = host;
        } else if panel_port.is_some() {
            s.web_host = "0.0.0.0".into();
        }
        let configured_port = s.web_port;
        if let Some(port) = env_non_blank("WEB_PORT").and_then(|value| parse_env_port(&value)) {
            s.web_port = port;
        } else if let Some(port) = panel_port
            && matches!(configured_port, 3028 | 8085)
        {
            s.web_port = port;
        }
        let public_url_from_env = env_non_blank("WEB_PUBLIC_URL");
        let public_url_overridden = public_url_from_env.is_some();
        let had_local_public_url = is_local_url(&s.web_public_url);
        if let Some(url) = public_url_from_env {
            s.web_public_url = trim_url(&url);
        } else if panel_port.is_some()
            && had_local_public_url
            && let Some(ip) = env_non_blank("SERVER_IP")
                .filter(|ip| !matches!(ip.as_str(), "0.0.0.0" | "::" | "127.0.0.1" | "localhost"))
        {
            s.web_public_url = format!("http://{ip}:{}", s.web_port);
        }
        s.web_public_url = trim_url(&s.web_public_url);
        if let Some(uri) = env_non_blank("WEB_REDIRECT_URI") {
            s.web_redirect_uri = uri.trim().to_string();
        } else if (public_url_overridden || (panel_port.is_some() && had_local_public_url))
            && (s.web_redirect_uri.trim().is_empty() || is_local_url(&s.web_redirect_uri))
        {
            s.web_redirect_uri = oauth_callback(&s.web_public_url);
        }
        s.web_redirect_uri = s.web_redirect_uri.trim().to_string();
        if let Some(origins) = env_non_blank("WEB_ALLOWED_ORIGINS") {
            s.web_allowed_origins = origins
                .split(',')
                .map(trim_url)
                .filter(|origin| !origin.is_empty())
                .collect();
        }
        s.web_allowed_origins = s
            .web_allowed_origins
            .iter()
            .map(|origin| trim_url(origin))
            .filter(|origin| is_http_url(origin))
            .collect();
        if is_http_url(&s.web_public_url) && !s.web_allowed_origins.contains(&s.web_public_url) {
            s.web_allowed_origins.push(s.web_public_url.clone());
        }
        if s.web_allowed_origins.is_empty() {
            s.web_allowed_origins.push(s.web_public_url.clone());
        }
        if let Some(value) =
            env_non_blank("WEB_SECURE_COOKIES").and_then(|value| parse_env_bool(&value))
        {
            s.web_secure_cookies = value;
        } else if s.web_public_url.starts_with("https://") {
            s.web_secure_cookies = true;
        }
        if let Some(value) =
            env_non_blank("WEB_TRUST_PROXY").and_then(|value| parse_env_bool(&value))
        {
            s.web_trust_proxy = value;
        }
        if let Some(value) = env_non_blank("WEB_HSTS").and_then(|value| parse_env_bool(&value)) {
            s.web_hsts = value;
        }
        s
    }

    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        if self
            .wrapped_timezone
            .trim()
            .parse::<chrono_tz::Tz>()
            .is_err()
        {
            issues.push(format!(
                "wrapped.timezone = '{}' nie jest poprawna strefa IANA (uzywam Europe/Warsaw).",
                self.wrapped_timezone
            ));
        }
        for (name, value) in [
            ("branding.primary-color", &self.brand_primary),
            ("branding.success-color", &self.brand_success),
            ("branding.warning-color", &self.brand_warning),
            ("branding.danger-color", &self.brand_danger),
            ("branding.muted-color", &self.brand_muted),
        ] {
            let trimmed = value.trim();
            if !(trimmed.len() == 7
                && trimmed.starts_with('#')
                && trimmed[1..].bytes().all(|b| b.is_ascii_hexdigit()))
            {
                issues.push(format!("{name} = '{value}' nie jest kolorem #RRGGBB."));
            }
        }
        if self.wrapped_max_renders < 1 || self.wrapped_max_renders > 8 {
            issues.push(format!(
                "wrapped.rendering.max-concurrent-renders = {} musi byc w zakresie 1-8.",
                self.wrapped_max_renders
            ));
        }
        if self.wrapped_max_queued < 1 || self.wrapped_max_queued > 256 {
            issues.push(format!(
                "wrapped.rendering.max-queued-renders = {} musi byc w zakresie 1-256.",
                self.wrapped_max_queued
            ));
        }
        if self.web_port < 1 || self.web_port > 65535 {
            issues.push(format!(
                "web.port = {} musi byc w zakresie 1-65535.",
                self.web_port
            ));
        }
        let host = self.web_host.trim();
        if host.is_empty()
            || host.contains("://")
            || host.contains('/')
            || host.chars().any(char::is_whitespace)
        {
            issues.push(format!(
                "web.host = '{}' powinno byc adresem IP lub nazwa hosta (np. 0.0.0.0).",
                self.web_host
            ));
        }
        if !is_http_url(&self.web_public_url) {
            issues.push(format!(
                "web.public-url = '{}' powinno zaczynac sie od http:// lub https://.",
                self.web_public_url
            ));
        }
        if !is_http_url(&self.web_redirect_uri) {
            issues.push(format!(
                "web.oauth.redirect-uri = '{}' powinno zaczynac sie od http:// lub https://.",
                self.web_redirect_uri
            ));
        }
        if !matches!(self.web_auth_mode.as_str(), "oauth" | "password") {
            issues.push(format!(
                "web.auth.mode = '{}' powinno byc 'oauth' albo 'password'.",
                self.web_auth_mode
            ));
        }
        if !matches!(
            self.log_level.as_str(),
            "trace" | "debug" | "info" | "warn" | "error"
        ) {
            issues.push(format!(
                "logging.level = '{}' powinno byc trace/debug/info/warn/error.",
                self.log_level
            ));
        }
        issues
    }
}
