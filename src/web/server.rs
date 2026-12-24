#![allow(clippy::collapsible_if)]
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use std::net::{IpAddr, SocketAddr};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::Router;
use base64::Engine;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tower_http::services::{ServeDir, ServeFile};

use crate::config::Settings;
use crate::core::{BotModule, BoxFuture, ModuleRegistration};
use crate::state::state;

use super::common::{
    bool_of, clamp_i32, clamp_i64, constant_time_eq, csv_field, csv_quote, error, field_error, forbidden, has, has_non_null, i32_of, i64_of, json_response, method_not_allowed,
    now, number_value, ok, parse_body_object, parse_query, q, q_bool, q_int, random_token,
    safe_download_name, str_list, str_of, str_opt, string_value, truncate_chars,
    truncate_suffix, valid_id,
};
use super::{analytics as web_analytics, anime, common, release, security, stores, versioning};

// ------------------------------------------------------------------ module

#[derive(Clone)]
struct WebState {
    #[allow(dead_code)]
    web_dir: PathBuf,
}

struct WebModule;

impl BotModule for WebModule {
    fn name(&self) -> &'static str {
        "panel www"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["workflows", "custom commands", "server backups", "automod", "analityka"]
    }

    fn start<'a>(&'a self) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            stores::job_init();
            release::init();
            release::start_background();
            crate::systems::backups::normalize_backups();
            let settings = crate::config_snapshot();
            if !settings.web_enabled {
                tracing::info!("[Web] Panel WWW wylaczony w konfiguracji.");
                return Ok(());
            }
            let host = settings.web_host.clone();
            let port = settings.web_port;
            let web_dir = find_web_dir();
            tokio::spawn(async move {
                if let Err(err) = run_server(host, port, web_dir).await {
                    tracing::error!("[Web] Blad serwera: {err}");
                }
            });
            Ok(())
        })
    }

    fn save<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            stores::audit_save();
            stores::notification_save();
            stores::preference_save();
            release::release_save();
        })
    }
}

inventory::submit! {
    ModuleRegistration { create: || Box::new(WebModule) }
}

fn find_web_dir() -> PathBuf {
    let candidates = [
        PathBuf::from("resources/web"),
        PathBuf::from("web"),
        PathBuf::from("../resources/web"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("web")))
            .unwrap_or_default(),
    ];
    for candidate in candidates {
        if candidate.join("index.html").exists() {
            return candidate;
        }
    }
    PathBuf::from("resources/web")
}

async fn run_server(host: String, port: i32, web_dir: PathBuf) -> Result<(), String> {
    let addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("bind {addr}: {e}"))?;
    let index = web_dir.join("index.html");
    let spa = ServeDir::new(&web_dir).fallback(ServeFile::new(index));
    let settings = crate::config_shared();
    let body_limit = (settings.web_max_upload_mb.max(1) as usize) * 1024 * 1024;
    let api = Router::new()
        .route("/api/v1/{*path}", any(dispatch))
        .layer(DefaultBodyLimit::max(body_limit))
        .with_state(WebState {
            web_dir: web_dir.clone(),
        });
    let app = api
        .fallback_service(spa)
        .layer(middleware::from_fn(security_headers));
    tracing::info!("[Web] Panel WWW dostepny pod http://{addr}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ sessions / auth

#[derive(Clone, Debug)]
pub struct Session {
    pub user_id: String,
    pub username: String,
    pub avatar: String,
    pub csrf: String,
    pub expires_at: i64,
}

struct PendingOAuth {
    verifier: String,
    expires_at: i64,
}

fn sessions() -> &'static Mutex<HashMap<String, Session>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Session>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn oauth_pending() -> &'static Mutex<HashMap<String, PendingOAuth>> {
    static STATES: OnceLock<Mutex<HashMap<String, PendingOAuth>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(cookie) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie.split(';') {
            let part = part.trim();
            if let Some(value) = part.strip_prefix("pookie_session=")
                && !value.is_empty() {
                    return Some(value.to_string());
                }
        }
    }
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string)
}

pub fn current_session(headers: &HeaderMap) -> Option<Session> {
    let token = token_from_headers(headers)?;
    let guard = sessions().lock().ok()?;
    let session = guard.get(&token)?;
    if session.expires_at < now() {
        return None;
    }
    Some(session.clone())
}

fn require_auth(headers: &HeaderMap) -> Result<Session, Response> {
    current_session(headers).ok_or_else(|| {
        error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Brak aktywnej sesji.",
        )
    })
}

fn create_session(user_id: &str, username: &str, avatar: &str, hours: i32) -> (String, Session) {
    let token = random_token(32);
    let session = Session {
        user_id: user_id.to_string(),
        username: username.to_string(),
        avatar: avatar.to_string(),
        csrf: random_token(24),
        expires_at: now() + hours.max(1) as i64 * 3600,
    };
    if let Ok(mut guard) = sessions().lock() {
        let now_ts = now();
        guard.retain(|_, existing| existing.expires_at >= now_ts);
        if guard.len() >= 10_000
            && let Some(oldest) = guard
                .iter()
                .min_by_key(|(_, existing)| existing.expires_at)
                .map(|(key, _)| key.clone())
        {
            guard.remove(&oldest);
        }
        guard.insert(token.clone(), session.clone());
    }
    (token, session)
}

pub fn temporary_session(user_id: &str, username: &str, hours: i32) -> (String, Session) {
    create_session(user_id, username, "", hours)
}

pub fn remove_session_token(token: &str) {
    if let Ok(mut guard) = sessions().lock() {
        guard.remove(token);
    }
}

fn session_cookie(token: &str, max_age: i64) -> String {
    let settings = crate::config_snapshot();
    let secure = settings.web_secure_cookies
        || settings.web_public_url.to_lowercase().starts_with("https://");
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "pookie_session={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    )
}

fn guild_allowed(guild_id: &str) -> bool {
    let settings = crate::config_snapshot();
    if settings.web_allowed_guilds.is_empty() {
        return true;
    }
    if settings.web_allowed_guilds.iter().any(|id| id == guild_id) {
        return true;
    }
    if settings.deploy_env == "staging" {
        return settings.staging_guild_id == guild_id;
    }
    false
}

fn oauth_secret(settings: &Settings) -> String {
    if !settings.web_client_secret.trim().is_empty() {
        return settings.web_client_secret.trim().to_string();
    }
    let path = state().data_dir.join("oauth-secret.txt");
    std::fs::read_to_string(path)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn oauth_issue(settings: &Settings) -> Option<String> {
    if settings.web_client_id.trim().is_empty() {
        return Some("Brak DISCORD_CLIENT_ID lub web.oauth.client-id.".to_string());
    }
    if oauth_secret(settings).is_empty() {
        return Some(
            "Brak DISCORD_CLIENT_SECRET, web.oauth.client-secret lub pliku data/oauth-secret.txt."
                .to_string(),
        );
    }
    if settings.web_redirect_uri.trim().is_empty() {
        return Some("Brak web.oauth.redirect-uri.".to_string());
    }
    None
}

fn redirect_to(location: &str) -> Response {
    let mut response = (StatusCode::FOUND, ()).into_response();
    if let Ok(value) = HeaderValue::from_str(location) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    response
}

fn redirect_public(settings: &Settings, suffix: &str) -> Response {
    let base = if settings.web_public_url.trim().is_empty() {
        format!("http://localhost:{}", settings.web_port)
    } else {
        settings.web_public_url.trim().trim_end_matches('/').to_string()
    };
    redirect_to(&format!("{base}{suffix}"))
}

fn sha256_base64_url(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hasher.finalize())
}

async fn resolve_auth_member() -> Option<(String, String, String)> {
    let settings = crate::config_snapshot();
    let ctx = crate::runtime::context()?;
    let guilds: Vec<Arc<serenity::all::Guild>> = ctx.cache.guilds().into_iter().filter(|guild_id| guild_allowed(&guild_id.get().to_string())).filter_map(|guild_id| ctx.cache.guild(guild_id).as_deref().cloned().map(Arc::new)).collect();
    if !settings.web_auth_user_id.trim().is_empty()
        && let Ok(user_id) = settings.web_auth_user_id.trim().parse::<u64>() {
            let user_id = serenity::all::UserId::new(user_id);
            for guild in &guilds {
                if let Some(member) = guild.members.get(&user_id) {
                    return Some(member_info_tuple(member));
                }
            }
            for guild in &guilds {
                if let Ok(member) = ctx.http.get_member(guild.id, user_id).await {
                    return Some(member_info_tuple(&member));
                }
            }
        }
    let guild = guilds.first()?;
    let owner_id = guild.owner_id;
    if let Some(member) = guild.members.get(&owner_id) {
        return Some(member_info_tuple(member));
    }
    ctx.http
        .get_member(guild.id, owner_id)
        .await
        .ok()
        .map(|member| member_info_tuple(&member))
}

fn member_info_tuple(member: &serenity::all::Member) -> (String, String, String) {
    let avatar = member
        .avatar_url()
        .or_else(|| Some(crate::utils::interaction::avatar_url(&member.user)))
        .unwrap_or_default();
    (
        member.user.id.get().to_string(),
        member.display_name().to_string(),
        avatar,
    )
}

async fn auth_me(headers: HeaderMap) -> Response {
    let session = match require_auth(&headers) {
        Ok(session) => session,
        Err(resp) => return resp,
    };
    let settings = crate::config_snapshot();
    let mut level = "none".to_string();
    let mut permissions: Vec<String> = Vec::new();
    if let Some(ctx) = crate::runtime::context()
        && let Ok(user_id) = session.user_id.parse::<u64>()
    {
        let user_id = serenity::all::UserId::new(user_id);
        for guild_id in ctx.cache.guilds() {
            if !guild_allowed(&guild_id.get().to_string()) {
                continue;
            }
            let Some(guild) = ctx.cache.guild(guild_id).as_deref().cloned().map(Arc::new) else {
                continue;
            };
            let member = guild.members.get(&user_id).cloned();
            let member = match member {
                Some(member) => Some(member),
                None => ctx.http.get_member(guild.id, user_id).await.ok(),
            };
            if let Some(member) = member {
                level = security::level_for(&guild, Some(&member), &settings).to_string();
                permissions = security::permissions_for(&guild, &member, &settings)
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                break;
            }
        }
    }
    ok(json!({
        "id": session.user_id,
        "username": session.username,
        "avatar": session.avatar,
        "csrf": session.csrf,
        "csrfToken": session.csrf,
        "level": level,
        "permissions": permissions,
    }))
}

async fn auth_methods() -> Response {
    let settings = crate::config_snapshot();
    ok(json!({
        "mode": settings.web_auth_mode,
        "password": !settings.web_auth_password.trim().is_empty(),
        "oauth": oauth_issue(&settings).is_none(),
    }))
}

async fn auth_login_get() -> Response {
    let settings = crate::config_snapshot();
    if oauth_issue(&settings).is_none() {
        let now = now();
        if let Ok(mut pending) = oauth_pending().lock() {
            pending.retain(|_, item| item.expires_at >= now);
            if pending.len() > 2048 {
                return error(
                    StatusCode::TOO_MANY_REQUESTS,
                    "oauth_busy",
                    "Zbyt wiele rozpoczętych logowań OAuth2.",
                );
            }
        }
        let state_token = random_token(24);
        let verifier = random_token(48);
        if let Ok(mut pending) = oauth_pending().lock() {
            pending.insert(
                state_token.clone(),
                PendingOAuth {
                    verifier: verifier.clone(),
                    expires_at: now + 600,
                },
            );
        }
        let challenge = sha256_base64_url(&verifier);
        let url = format!(
            "https://discord.com/oauth2/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
            urlencoding::encode(settings.web_client_id.trim()),
            urlencoding::encode(settings.web_redirect_uri.trim()),
            urlencoding::encode("identify guilds"),
            urlencoding::encode(&state_token),
            urlencoding::encode(&challenge)
        );
        return redirect_to(&url);
    }
    if !settings.web_auth_password.trim().is_empty() {
        return redirect_public(&settings, "/");
    }
    let message = oauth_issue(&settings).unwrap_or_else(|| "OAuth nie jest skonfigurowany.".to_string());
    error(StatusCode::SERVICE_UNAVAILABLE, "oauth_not_configured", &message)
}

async fn auth_login_post(headers: HeaderMap, body: &Bytes) -> Response {
    let _ = headers;
    let settings = crate::config_snapshot();
    let expected = settings.web_auth_password.trim();
    if expected.is_empty() {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "password_not_configured",
            "Hasło panelu nie jest ustawione. Sprawdź web.auth.password w config.toml.",
        );
    }
    let payload = match parse_body_object(body) {
        Ok(value) => value,
        Err(resp) => return resp,
    };
    let provided = str_of(&payload, "password", "");
    if !constant_time_eq(&provided, expected) {
        return error(
            StatusCode::UNAUTHORIZED,
            "invalid_password",
            "Nieprawidłowe hasło.",
        );
    }
    let Some((user_id, username, avatar)) = resolve_auth_member().await else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "auth_member_missing",
            "Nie znaleziono konta Discord dla sesji. Ustaw web.auth.discord-user-id.",
        );
    };
    let remember = bool_of(&payload, "remember", false);
    let hours = if remember {
        settings.web_session_hours.max(24 * 30)
    } else {
        settings.web_session_hours
    };
    let (token, session) = create_session(&user_id, &username, &avatar, hours);
    let mut response = ok(json!({
        "ok": true,
        "csrf": session.csrf,
        "csrfToken": session.csrf,
        "userId": session.user_id,
        "user": { "id": session.user_id, "username": session.username, "avatar": session.avatar },
    }));
    if let Ok(value) = HeaderValue::from_str(&session_cookie(&token, hours as i64 * 3600)) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

async fn auth_callback(query: &HashMap<String, String>) -> Response {
    let settings = crate::config_snapshot();
    let Some(code) = query.get("code").filter(|value| !value.is_empty()) else {
        return redirect_public(&settings, "/?login=error");
    };
    let Some(state_token) = query.get("state").filter(|value| !value.is_empty()) else {
        return redirect_public(&settings, "/?login=error");
    };
    if let Some(issuer) = query.get("iss")
        && issuer != "https://discord.com"
    {
        return redirect_public(&settings, "/?login=error");
    }
    let pending = oauth_pending()
        .lock()
        .ok()
        .and_then(|mut guard| guard.remove(state_token));
    let Some(pending) = pending.filter(|item| item.expires_at >= now()) else {
        tracing::error!("[OAuth] Nieprawidłowy lub wygasły state.");
        return redirect_public(&settings, "/?login=error");
    };
    let form = format!(
        "client_id={}&client_secret={}&grant_type=authorization_code&code={}&redirect_uri={}&code_verifier={}",
        urlencoding::encode(settings.web_client_id.trim()),
        urlencoding::encode(&oauth_secret(&settings)),
        urlencoding::encode(code),
        urlencoding::encode(settings.web_redirect_uri.trim()),
        urlencoding::encode(&pending.verifier)
    );
    let token_text = match crate::utils::http::post_form(
        "https://discord.com/api/oauth2/token",
        &form,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(text) => text,
        Err(err) => {
            tracing::error!("[OAuth] {err}");
            return redirect_public(&settings, "/?login=error");
        }
    };
    let token_json: Value = serde_json::from_str(&token_text).unwrap_or(Value::Null);
    let Some(access_token) = token_json.get("access_token").and_then(Value::as_str) else {
        return redirect_public(&settings, "/?login=error");
    };
    let user_text = match crate::utils::http::get_json(
        "https://discord.com/api/users/@me",
        access_token,
        Duration::from_secs(10),
    )
    .await
    {
        Ok(text) => text,
        Err(err) => {
            tracing::error!("[OAuth] {err}");
            return redirect_public(&settings, "/?login=error");
        }
    };
    let user: Value = serde_json::from_str(&user_text).unwrap_or(Value::Null);
    let user_id = user.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let username = user
        .get("global_name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| user.get("username").and_then(Value::as_str))
        .unwrap_or("Użytkownik")
        .to_string();
    if user_id.is_empty() {
        return redirect_public(&settings, "/?login=error");
    }
    let avatar = user
        .get("avatar")
        .and_then(Value::as_str)
        .map(|hash| format!("https://cdn.discordapp.com/avatars/{user_id}/{hash}.png?size=128"))
        .unwrap_or_default();
    let _ = crate::utils::http::get_json(
        "https://discord.com/api/users/@me/guilds",
        access_token,
        Duration::from_secs(10),
    )
    .await;
    let hours = settings.web_session_hours;
    let (token, _session) = create_session(&user_id, &username, &avatar, hours);
    let mut response = redirect_public(&settings, "/?login=ok");
    if let Ok(value) = HeaderValue::from_str(&session_cookie(&token, hours as i64 * 3600)) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

async fn auth_logout(headers: HeaderMap) -> Response {
    if let Some(token) = token_from_headers(&headers)
        && let Ok(mut guard) = sessions().lock()
    {
        guard.remove(&token);
    }
    let mut response = ok(json!({}));
    let settings = crate::config_shared();
    let secure = settings.web_secure_cookies
        || settings.web_public_url.to_lowercase().starts_with("https://");
    let cookie = format!(
        "pookie_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    );
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

// ------------------------------------------------------------------ guild context / helpers

#[derive(Clone)]
pub struct GuildContext {
    pub guild: Arc<serenity::all::Guild>,
    pub member: serenity::all::Member,
}

impl GuildContext {
    pub fn guild_id(&self) -> String {
        self.guild.id.get().to_string()
    }

    pub fn member_id(&self) -> String {
        self.member.user.id.get().to_string()
    }

    pub fn settings(&self) -> Settings {
        crate::config_snapshot()
    }

    pub fn permissions(&self) -> Vec<&'static str> {
        security::permissions_for(&self.guild, &self.member, &self.settings())
    }

    pub fn has(&self, permission: &str) -> bool {
        self.permissions().contains(&permission)
    }

    pub fn can(&self, permission: &str) -> bool {
        self.has(permission)
    }

    pub fn member_name(&self) -> String {
        self.member.display_name().to_string()
    }

    pub fn avatar(&self) -> String {
        self.member
            .avatar_url()
            .unwrap_or_else(|| crate::utils::interaction::avatar_url(&self.member.user))
    }
}

async fn resolve_member(
    ctx: &serenity::all::Context,
    guild: &serenity::all::Guild,
    user_id: &str,
) -> Option<serenity::all::Member> {
    let numeric = user_id.trim().parse::<u64>().ok()?;
    let id = serenity::all::UserId::new(numeric);
    if let Some(member) = guild.members.get(&id) {
        return Some(member.clone());
    }
    ctx.http.get_member(guild.id, id).await.ok()
}

async fn guild_context(session: &Session, guild_id: &str) -> Result<GuildContext, Response> {
    if !valid_id(guild_id) || !guild_allowed(guild_id) {
        return Err(forbidden());
    }
    let Some(ctx) = crate::runtime::context() else {
        return Err(forbidden());
    };
    let Ok(gid) = guild_id.parse::<u64>() else {
        return Err(forbidden());
    };
    let Some(guild) = ctx.cache.guild(serenity::all::GuildId::new(gid)).as_deref().cloned().map(Arc::new) else { return Err(forbidden()); }; let Some(member) = resolve_member(ctx, &guild, &session.user_id).await else { return Err(forbidden()); }; Ok(GuildContext { guild, member })
}

async fn any_member(session: &Session) -> Option<GuildContext> {
    let ctx = crate::runtime::context()?;
    let guild_ids: Vec<_> = ctx.cache.guilds().to_vec();
    for guild_id in guild_ids {
        if !guild_allowed(&guild_id.get().to_string()) {
            continue;
        }
        let Some(guild) = ctx.cache.guild(guild_id).as_deref().cloned().map(Arc::new) else { continue; }; if let Some(member) = resolve_member(ctx, &guild, &session.user_id).await { return Some(GuildContext { guild, member }); }
    }
    None
}

fn process_uptime_ms() -> i64 {
    crate::metrics::uptime_ms() as i64
}

fn json_to_string(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn member_json(guild: &serenity::all::Guild, member: &serenity::all::Member) -> Value {
    let online = guild
        .presences
        .get(&member.user.id)
        .map(|presence| presence.status != serenity::all::OnlineStatus::Offline)
        .unwrap_or(false);
    json!({
        "id": member.user.id.get().to_string(),
        "name": member.display_name(),
        "avatar": member
            .avatar_url()
            .unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
        "joinedAt": member.joined_at.map(|time| time.unix_timestamp()).unwrap_or(0),
        "online": online,
    })
}

fn member_summary(guild: &serenity::all::Guild, member: &serenity::all::Member) -> Value {
    let mut result = member_json(guild, member);
    let highest = member
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .max_by_key(|role| role.position)
        .map(|role| role.name.to_string());
    let entry = state().levels.snapshot(&member.user.id.get().to_string());
    if let Some(obj) = result.as_object_mut() {
        obj.insert("highestRole".into(), highest.map(Value::String).unwrap_or(Value::Null));
        if let Some(entry) = entry {
            obj.insert(
                "levels".into(),
                json!({
                    "textLevel": entry.text_level,
                    "textXp": entry.text_xp,
                    "voiceLevel": entry.voice_level,
                    "voiceXp": entry.voice_xp,
                }),
            );
            obj.insert("textLevel".into(), json!(entry.text_level));
            obj.insert("voiceLevel".into(), json!(entry.voice_level));
            obj.insert("xp".into(), json!(entry.total()));
        }
    }
    result
}

fn levels_json(entry: &crate::storage::LevelEntry) -> Value {
    json!({
        "textLevel": entry.text_level,
        "textXp": entry.text_xp,
        "voiceLevel": entry.voice_level,
        "voiceXp": entry.voice_xp,
    })
}

fn channel_json(
    guild: &serenity::all::Guild,
    channel: &serenity::all::GuildChannel,
) -> Value {
    let mut item = json!({
        "id": channel.id.get().to_string(),
        "name": channel.base.name.to_string(),
        "type": channel.base.kind.name().to_lowercase(),
        "position": channel.position,
        "parentId": channel.parent_id.map(|id| id.get().to_string()).unwrap_or_default(),
    });
    if let Some(obj) = item.as_object_mut() {
        if matches!(
            channel.base.kind,
            serenity::all::ChannelType::Text
                | serenity::all::ChannelType::News
                | serenity::all::ChannelType::Forum
        ) {
            obj.insert(
                "topic".into(),
                channel
                    .topic
                    .as_ref()
                    .map(|topic| json!(topic.to_string()))
                    .unwrap_or(Value::Null),
            );
            obj.insert(
                "slowmode".into(),
                json!(channel
                    .base
                    .rate_limit_per_user
                    .map(|value| value.get())
                    .unwrap_or(0)),
            );
            obj.insert("nsfw".into(), json!(channel.nsfw));
        } else if channel.base.kind == serenity::all::ChannelType::Voice {
            obj.insert(
                "userLimit".into(),
                json!(channel.user_limit.map(|value| value.get()).unwrap_or(0)),
            );
            let members = guild
                .voice_states
                .iter()
                .filter(|voice| voice.channel_id == Some(channel.id))
                .count();
            obj.insert("members".into(), json!(members));
        }
    }
    item
}

fn guild_channel<'a>(guild: &'a serenity::all::Guild, id: &str) -> Option<&'a serenity::all::GuildChannel> {
    let numeric = id.trim().parse::<u64>().ok()?;
    guild
        .viewable_channels
        .get(&serenity::all::ChannelId::new(numeric))
}

fn role_counts(guild: &serenity::all::Guild) -> HashMap<serenity::all::RoleId, usize> {
    let mut counts = HashMap::new();
    for member in guild.members.iter() {
        for role_id in member.roles.iter() {
            *counts.entry(*role_id).or_insert(0) += 1;
        }
    }
    counts
}

// ------------------------------------------------------------------ dispatch

struct RateWindow {
    started: i64,
    count: u32,
}

fn rate_limits() -> &'static Mutex<HashMap<(IpAddr, u8), RateWindow>> {
    static LIMITS: OnceLock<Mutex<HashMap<(IpAddr, u8), RateWindow>>> = OnceLock::new();
    LIMITS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn client_ip(headers: &HeaderMap, peer: IpAddr, trust_proxy: bool) -> IpAddr {
    if trust_proxy
        && let Some(value) = headers
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
        && let Some(first) = value.split(',').next()
        && let Ok(ip) = first.trim().parse::<IpAddr>()
    {
        return ip;
    }
    peer
}

fn rate_limit_retry(ip: IpAddr, bucket: u8, limit: u32) -> Option<u64> {
    let now = now();
    let Ok(mut guard) = rate_limits().lock() else {
        return None;
    };
    if guard.len() > 10_000 {
        guard.retain(|_, window| now - window.started < 120);
    }
    let window = guard.entry((ip, bucket)).or_insert(RateWindow {
        started: now,
        count: 0,
    });
    if now - window.started >= 60 {
        window.started = now;
        window.count = 0;
    }
    if window.count >= limit {
        return Some((60 - (now - window.started)).max(1) as u64);
    }
    window.count = window.count.saturating_add(1);
    None
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert("X-Content-Type-Options", HeaderValue::from_static("nosniff"));
    headers.insert("X-Frame-Options", HeaderValue::from_static("DENY"));
    headers.insert(
        "Referrer-Policy",
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        "Permissions-Policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    if crate::config_shared().web_hsts {
        headers.insert(
            "Strict-Transport-Security",
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    response
}

async fn dispatch(
    State(_web): State<WebState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let settings = crate::config_shared();
    let client = client_ip(&headers, peer.ip(), settings.web_trust_proxy);
    if let Some(retry_after) =
        rate_limit_retry(client, 0, settings.web_rate_limit.max(10) as u32)
    {
        let mut response = error(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Zbyt wiele zapytan. Spróbuj ponownie za chwile.",
        );
        if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
            response.headers_mut().insert("Retry-After", value);
        }
        return response;
    }
    let path = uri.path().trim_end_matches('/').to_string();
    let path = if path.is_empty() { "/".to_string() } else { path };
    if matches!(path.as_str(), "/api/v1/auth/login" | "/api/v1/auth/callback")
        && let Some(retry_after) = rate_limit_retry(client, 1, 20)
    {
        let mut response = error(
            StatusCode::TOO_MANY_REQUESTS,
            "auth_rate_limited",
            "Zbyt wiele prob logowania. Spróbuj ponownie za chwile.",
        );
        if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
            response.headers_mut().insert("Retry-After", value);
        }
        return response;
    }
    let query = parse_query(uri.query());

    if path == "/api/v1/health" {
        return health().await;
    }
    if path == "/api/v1/auth/methods" {
        return auth_methods().await;
    }
    if path == "/api/v1/auth/login" {
        if method == Method::POST {
            return auth_login_post(headers, &body).await;
        }
        return auth_login_get().await;
    }
    if path == "/api/v1/auth/callback" {
        return auth_callback(&query).await;
    }

    let session = match require_auth(&headers) {
        Ok(session) => session,
        Err(resp) => return resp,
    };
    let safe = matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe {
        let provided = headers
            .get("X-CSRF-Token")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        if !constant_time_eq(&session.csrf, provided) {
            return error(StatusCode::FORBIDDEN, "csrf", "Nieprawidłowy token CSRF.");
        }
    }

    if path == "/api/v1/auth/me" {
        return auth_me(headers).await;
    }
    if path == "/api/v1/auth/logout" {
        if method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        return auth_logout(headers).await;
    }
    if let Some(rest) = path.strip_prefix("/api/v1/me/") {
        let rest: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
        return handle_me(&session, &rest, &method, &body);
    }
    if path == "/api/v1/guilds" {
        if method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        return guilds(&session).await;
    }
    if path == "/api/v1/system/status" {
        return system_status(&session).await;
    }
    if path == "/api/v1/system/health" {
        return system_health(&session).await;
    }
    if path == "/api/v1/system/diagnostics" {
        return system_diagnostics(&session, &method).await;
    }
    if path == "/api/v1/system/logs" {
        return system_logs(&session, &query, false).await;
    }
    if path == "/api/v1/system/logs/groups" {
        return system_logs(&session, &query, true).await;
    }
    if path == "/api/v1/events" {
        if method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        return events_stream();
    }
    if let Some(rest) = path.strip_prefix("/api/v1/release/") {
        let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
        return release_api(&session, &parts, &method, &query, &body).await;
    }
    if let Some(rest) = path.strip_prefix("/api/v1/guilds/") {
        let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
        if parts.is_empty() {
            return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono endpointu.");
        }
        let guild_id = parts[0];
        let ctx = match guild_context(&session, guild_id).await {
            Ok(ctx) => ctx,
            Err(resp) => return resp,
        };
        if parts.len() == 1 {
            if method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            return guild_detail(&ctx);
        }
        let resource = parts[1];
        let rest = &parts[2..];
        let response = match resource {
            "dashboard" => {
                if rest.first() == Some(&"widgets") {
                    dashboard_widgets(&ctx)
                } else {
                    dashboard(&ctx)
                }
            }
            "activity" => guild_activity(&ctx, &query),
            "commands" => commands_resource(&ctx, rest, &method, &query, &body).await,
            "collection" => collection_api(&ctx, rest, &method, &body).await,
            "economy" => economy_api(&ctx, &method, &body).await,
            "progression" => progression_api(&ctx, rest, &method, &query, &body).await,
            "analytics" => analytics(&ctx, &query),
            "member-events" => {
                if rest.first() == Some(&"export") {
                    member_events_export(&ctx, &query)
                } else {
                    member_events(&ctx, &query)
                }
            }
            "search" => search(&ctx, &query),
            "users" => users_resource(&ctx, rest, &method, &query, &body).await,
            "channels" => channels_api(&ctx, &method, &query, &body).await,
            "roles" => roles_api(&ctx, &method, &query, &body).await,
            "leveling" => leveling_resource(&ctx, rest, &method, &body).await,
            "wrapped" => wrapped_resource(&ctx, rest, &method, &query).await,
            "audit" => audit_resource(&ctx, rest, &method, &query, &body).await,
            "alerts" => alerts_resource(&ctx, rest, &method, &query, &body).await,
            "preferences" => guild_preferences(&ctx, &method, &body),
            "notifications" => notifications_resource(&ctx, rest, &method, &query, &body),
            "jobs" => jobs_resource(&ctx, rest, &method, &query).await,
            "giveaways" => giveaways_resource(&ctx, &method, &query, &body).await,
            "polls" => polls_resource(&ctx, &method, &query, &body),
            "suggestions" => suggestions_resource(&ctx, &method, &query, &body),
            "tickets" => tickets_resource(&ctx, &method, &query, &body).await,
            "weekly" => guild_weekly(&ctx),
            "invites" => guild_invites(&ctx),
            "quiz" => guild_quiz(&ctx),
            "coinflip" => guild_coinflip(&ctx),
            "logs" => guild_logs(&ctx, &query).await,
            "message-logs" => message_logs_resource(&ctx, rest, &method, &query).await,
            "permissions" => permissions_resource(&ctx, rest, &method, &query, &body).await,
            "admin-suite" => admin_suite_resource(&ctx, rest, &method, &body).await,
            "workflows" => workflows_resource(&ctx, rest, &method, &body),
            "custom-commands" => custom_commands_resource(&ctx, rest, &method, &body).await,
            "server-backups" => server_backups_resource(&ctx, rest, &method, &body).await,
            "automod" => automod_resource(&ctx, &method, &body),
            "welcome" => welcome_api(&ctx),
            "anime" => anime::handle(&ctx, rest, &method, &query, &body).await,
            "moderation" => moderation_api(&ctx, rest).await,
            "tempvoice" => tempvoice_resource(&ctx, &method, &query, &body).await,
            "questions" => questions_resource(&ctx, rest, &method, &query, &body).await,
            "config" => config_resource(&ctx, rest, &method, &query, &body).await,
            "templates" => templates_resource(&ctx, rest, &method, &query, &body),
            "messages" => messages_resource(&ctx, &method, &query, &body).await,
            _ => error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono endpointu."),
        };
        if !safe {
            let payload = json!({
                "path": path,
                "method": method.as_str(),
                "timestamp": chrono::Utc::now().timestamp_millis(),
                "guildId": guild_id,
            });
            broadcast_event("data", payload);
        }
        return response;
    }
    error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono endpointu.")
}

// ------------------------------------------------------------------ health / system

async fn health() -> Response {
    let settings = crate::config_snapshot();
    let schema = release::schema_status();
    let connected = crate::runtime::context().is_some();
    ok(json!({
        "status": "ok",
        "name": "Pookie-chan",
        "version": "1.0",
        "time": now(),
        "environment": settings.deploy_env,
        "schemaVersion": schema.get("currentVersion").cloned().unwrap_or(json!(0)),
        "schemaValid": schema.get("valid").cloned().unwrap_or(json!(false)),
        "bot": connected,
        "jdaStatus": if connected { "CONNECTED" } else { "OFFLINE" },
        "runtimeStatus": if connected { "CONNECTED" } else { "OFFLINE" },
        "runtime": "Rust / Serenity",
        "oauthConfigured": oauth_issue(&settings).is_none(),
    }))
}

async fn guilds(session: &Session) -> Response {
    let settings = crate::config_snapshot();
    let mut list = Vec::new();
    if let Some(ctx) = crate::runtime::context() {
        let guild_ids: Vec<_> = ctx.cache.guilds().to_vec();
        for guild_id in guild_ids {
            if !guild_allowed(&guild_id.get().to_string()) {
                continue;
            }
            let Some(guild) = ctx.cache.guild(guild_id).as_deref().cloned().map(Arc::new) else {
                continue;
            };
            let Some(member) = resolve_member(ctx, &guild, &session.user_id).await else {
                continue;
            };
            let permissions: Vec<String> =
                security::permissions_for(&guild, &member, &settings)
                    .into_iter()
                    .map(str::to_string)
                    .collect();
            list.push(json!({
                "id": guild_id.get().to_string(),
                "name": guild.name.to_string(),
                "icon": guild.icon_url(),
                "members": guild.member_count.get(),
                "level": security::level_for(&guild, Some(&member), &settings),
                "permissions": permissions,
            }));
        }
    }
    ok(Value::Array(list))
}

fn guild_detail(ctx: &GuildContext) -> Response {
    let settings = ctx.settings();
    let permissions: Vec<String> = security::permissions_for(&ctx.guild, &ctx.member, &settings)
        .into_iter()
        .map(str::to_string)
        .collect();
    ok(json!({
        "id": ctx.guild.id.get().to_string(),
        "name": ctx.guild.name.to_string(),
        "icon": ctx.guild.icon_url(),
        "members": ctx.guild.member_count.get(),
        "membersCached": ctx.guild.members.len(),
        "channels": ctx.guild.viewable_channels.len(),
        "roles": ctx.guild.roles.len(),
        "level": security::level_for(&ctx.guild, Some(&ctx.member), &settings),
        "permissions": permissions,
    }))
}

fn jda_status() -> &'static str {
    if crate::runtime::context().is_some() {
        "CONNECTED"
    } else {
        "OFFLINE"
    }
}

async fn system_status(session: &Session) -> Response {
    let Some(ctx) = any_member(session).await else {
        return forbidden();
    };
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let settings = crate::config_snapshot();
    let schema = release::schema_status();
    let modules_status = crate::module_manager().status();
    let modules: Vec<Value> = modules_status
        .iter()
        .map(|(name, active)| json!({ "name": name, "active": active }))
        .collect();
    let mut members_total = 0i64;
    let mut members_cached = 0i64;
    if let Some(runtime) = crate::runtime::context() {
        for guild_id in runtime.cache.guilds() {
            if let Some(guild) = runtime.cache.guild(guild_id) {
                members_total += guild.member_count.get() as i64;
                members_cached += guild.members.len() as i64;
            }
        }
    }
    let uptime = process_uptime_ms();
    let process = crate::utils::sysinfo::stats();
    ok(json!({
        "jdaStatus": jda_status(),
        "runtimeStatus": jda_status(),
        "environment": settings.deploy_env,
        "schemaVersion": schema.get("currentVersion").cloned().unwrap_or(json!(0)),
        "runtimeVersion": "Serenity (Rust)",
        "language": "Rust",
        "jdaVersion": "Serenity (Rust)",
        "javaVersion": "Rust",
        "pluginVersion": "1.0",
        "uptime": uptime,
        "uptimeMs": uptime,
        "memoryUsed": process.memory_used,
        "memoryMax": process.memory_total,
        "cpuPercent": (process.cpu_percent * 10.0).round() / 10.0,
        "threads": process.threads,
        "gatewayPing": crate::metrics::gateway_ping_ms(),
        "renderActive": crate::metrics::render_active(),
        "renderPending": crate::metrics::render_pending(),
        "lastSaveMillis": crate::metrics::last_save_ms(),
        "metrics": crate::metrics::snapshot(),
        "analytics": true,
        "publicUrl": settings.web_public_url,
        "membersTotal": members_total,
        "membersCached": members_cached,
        "memberCacheComplete": members_cached >= members_total,
        "modules": modules,
        "moduleStatus": modules_status,
    }))
}

async fn system_health(session: &Session) -> Response {
    let Some(ctx) = any_member(session).await else {
        return forbidden();
    };
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let settings = crate::config_snapshot();
    let schema = release::schema_verify();
    let schema_valid = schema.get("valid").and_then(Value::as_bool).unwrap_or(false);
    let data_folder = state().data_dir.clone();
    let readable = std::fs::read_dir(&data_folder).is_ok();
    let writable = readable && !std::fs::metadata(&data_folder).map(|m| m.permissions().readonly()).unwrap_or(false);
    let files: Vec<Value> = [
        "analytics.json",
        "questions.json",
        "web-audit.json",
        "web-alerts.json",
        "giveaways.json",
        "giveaway-history.json",
        "polls.json",
        "member-events.json",
        "leveling.json",
        "web-layouts.json",
    ]
    .iter()
    .map(|name| {
        let path = data_folder.join(name);
        let exists = path.exists();
        json!({
            "name": name,
            "exists": exists,
            "bytes": if exists { std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) } else { 0 },
        })
    })
    .collect();
    let modules_status = crate::module_manager().status();
    let modules: Vec<Value> = modules_status
        .iter()
        .map(|(name, active)| json!({ "name": name, "active": active }))
        .collect();
    let inactive_modules = modules_status
        .values()
        .filter(|active| !**active)
        .count();
    let guilds_count = crate::runtime::context()
        .map(|rt| rt.cache.guilds().len() as i64)
        .unwrap_or(0);
    let processors = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1);
    let discord_status = if crate::runtime::context().is_some() {
        "healthy"
    } else {
        "unhealthy"
    };
    let storage_status = if readable && writable {
        "healthy"
    } else {
        "unhealthy"
    };
    let memory_status = "healthy";
    let scheduler_list = crate::systems::scheduler::list();
    let scheduler_items = scheduler_list
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let scheduler_errors = scheduler_items
        .iter()
        .filter(|item| item.get("lastStatus").and_then(Value::as_str) == Some("error"))
        .count();
    let scheduler_status = if scheduler_errors > 0 { "degraded" } else { "healthy" };
    let scheduler_health: Vec<Value> = scheduler_items
        .iter()
        .map(|item| {
            let running = item.get("running").and_then(Value::as_bool).unwrap_or(false);
            let status = item.get("lastStatus").and_then(Value::as_str).unwrap_or("idle");
            let duration = item
                .get("lastDurationMs")
                .and_then(Value::as_u64)
                .map(|ms| format!("{ms} ms"))
                .unwrap_or_else(|| "brak przebiegu".to_string());
            let error = item.get("lastError").and_then(Value::as_str).unwrap_or("");
            let detail = if error.is_empty() {
                format!("Status: {status} • czas: {duration}")
            } else {
                format!("Status: {status} • czas: {duration} • błąd: {error}")
            };
            json!({
                "id": item.get("id").cloned().unwrap_or(Value::Null),
                "name": item.get("name").cloned().unwrap_or(Value::Null),
                "module": item.get("module").cloned().unwrap_or(Value::Null),
                "active": running || status != "error",
                "lastStatus": status,
                "lastRunAt": item.get("lastRunAt").cloned().unwrap_or(Value::Null),
                "detail": detail,
            })
        })
        .collect();
    let schema_status = if schema_valid { "healthy" } else { "unhealthy" };
    let api_status = "healthy";
    let overall = if [discord_status, storage_status, memory_status, scheduler_status, schema_status, api_status].contains(&"unhealthy")
    {
        "unhealthy"
    } else if [discord_status, storage_status, memory_status, scheduler_status, schema_status, api_status].contains(&"degraded")
    {
        "degraded"
    } else {
        "healthy"
    };
    let process = crate::utils::sysinfo::stats();
    let memory_percent = if process.memory_total > 0 {
        (process.memory_used as f64 * 1000.0 / process.memory_total as f64).round() / 10.0
    } else {
        0.0
    };
    let runtime = crate::metrics::runtime_snapshot();
    ok(json!({
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "uptime": process_uptime_ms(),
        "jdaStatus": jda_status(),
        "runtimeStatus": jda_status(),
        "runtimeVersion": "Serenity (Rust)",
        "language": "Rust",
        "environment": settings.deploy_env,
        "schemaVersion": schema.get("currentVersion").cloned().unwrap_or(json!(0)),
        "gatewayPing": crate::metrics::gateway_ping_ms(),
        "guilds": guilds_count,
        "schema": schema,
        "memoryUsed": process.memory_used,
        "memoryMax": process.memory_total,
        "memoryPercent": memory_percent,
        "cpuPercent": (process.cpu_percent * 10.0).round() / 10.0,
        "threads": if process.threads > 0 { process.threads } else { runtime.get("workers").and_then(Value::as_u64).unwrap_or(1) },
        "processors": processors,
        "loadAverage": 0.0,
        "renderActive": crate::metrics::render_active(),
        "renderPending": crate::metrics::render_pending(),
        "lastSaveMillis": crate::metrics::last_save_ms(),
        "metrics": crate::metrics::snapshot(),
        "apiRequests": 0,
        "apiErrors": 0,
        "apiAvgMs": 0,
        "lastApiError": null,
        "dataFolder": data_folder.display().to_string(),
        "storageReadable": readable,
        "storageWritable": writable,
        "files": files,
        "modules": modules,
        "inactiveModules": inactive_modules,
        "schedulers": scheduler_health,
        "automationActive": modules_status.len() - inactive_modules,
        "automationTotal": modules_status.len(),
        "discordStatus": discord_status,
        "storageStatus": storage_status,
        "memoryStatus": memory_status,
        "schedulerStatus": scheduler_status,
        "schemaStatus": schema_status,
        "apiStatus": api_status,
        "overall": overall,
    }))
}

fn diagnostic(name: &str, healthy: bool, detail: &str) -> Value {
    json!({
        "name": name,
        "status": if healthy { "healthy" } else { "unhealthy" },
        "detail": detail,
    })
}

fn diagnostic_status(name: &str, status: &str, detail: &str) -> Value {
    json!({ "name": name, "status": status, "detail": detail })
}

async fn system_diagnostics(session: &Session, method: &Method) -> Response {
    let Some(ctx) = any_member(session).await else {
        return forbidden();
    };
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    if *method != Method::POST {
        return error(StatusCode::FORBIDDEN, "forbidden", "Brak uprawnień.");
    }
    let settings = ctx.settings();
    let mut checks = Vec::new();
    let connected = crate::runtime::context().is_some();
    checks.push(diagnostic(
        "Discord",
        connected,
        if connected { "Status: CONNECTED" } else { "Brak instancji bota." },
    ));
    let folder = state().data_dir.clone();
    checks.push(diagnostic(
        "Storage",
        folder.exists() && std::fs::read_dir(&folder).is_ok(),
        &folder.display().to_string(),
    ));
    checks.push(diagnostic("Analityka", true, "Moduł aktywny."));
    checks.push(diagnostic("SaveManager", true, "Zapis danych aktywny."));
    let inactive = crate::module_manager()
        .status()
        .values()
        .filter(|active| !**active)
        .count();
    let inactive_detail = if inactive == 0 {
        "Wszystkie moduły aktywne.".to_string()
    } else {
        format!("{inactive} modułów nieaktywnych.")
    };
    checks.push(diagnostic("Moduły", inactive == 0, &inactive_detail));
    checks.push(diagnostic(
        "Alert store",
        true,
        &format!("Magazyn alertów: {} wpisów.", stores::alert_count_all()),
    ));
    checks.push(diagnostic_status(
        "Scheduler pytań",
        if crate::module_manager().status().get("pytanie dnia").copied().unwrap_or(false) {
            "healthy"
        } else {
            "degraded"
        },
        "Harmonogram pytań dnia.",
    ));
    checks.push(diagnostic_status(
        "Zadania w tle",
        "healthy",
        &format!(
            "Aktywne zadania: {}, historia: {}",
            stores::job_running(),
            stores::job_total()
        ),
    ));
    checks.push(diagnostic_status(
        "Automatyzacje",
        if inactive == 0 { "healthy" } else { "degraded" },
        &inactive_detail,
    ));
    let check_channel = |name: &str, id: &str| -> Value {
        if id.trim().is_empty() {
            return diagnostic_status(name, "warning", "Kanał nie jest skonfigurowany.");
        }
        match guild_channel(&ctx.guild, id) {
            Some(channel) => diagnostic(
                name,
                true,
                &format!("#{} (bot może go używać)", channel.base.name),
            ),
            None => diagnostic(
                name,
                false,
                &format!("Kanał {id} nie istnieje na serwerze."),
            ),
        }
    };
    let check_role = |name: &str, id: &str| -> Value {
        if id.trim().is_empty() {
            return diagnostic_status(name, "warning", "Rola nie jest skonfigurowana.");
        }
        match id.trim().parse::<u64>().ok().and_then(|raw| ctx.guild.roles.get(&serenity::all::RoleId::new(raw))) {
            Some(role) => diagnostic(
                name,
                true,
                &format!("{} (pozycja {})", role.name, role.position),
            ),
            None => diagnostic(name, false, &format!("Rola {id} nie istnieje.")),
        }
    };
    checks.push(check_channel("Kanał ticketów", &settings.ticket_channel));
    checks.push(check_channel("Kanał pytań", &settings.question_channel));
    checks.push(check_channel("Kanał powitań", &settings.welcome_channel));
    checks.push(check_channel("Kanał regulaminu", &settings.rules_channel));
    checks.push(check_channel("Kanał anime", &settings.anime_channel));
    checks.push(check_channel("Kanał logów", &settings.log_channel));
    checks.push(check_channel("Kanał moderacji", &settings.mod_log_channel));
    checks.push(check_channel("Kanał wrapped", &settings.wrapped_channel));
    checks.push(check_role("Rola wsparcia", &settings.support_role));
    checks.push(check_role("Rola weryfikacji", &settings.verify_role));
    checks.push(check_role("Rola pytań", &settings.question_role));
    checks.push(check_role("Rola automatyczna", &settings.auto_role));
    ok(json!({
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "checks": checks,
    }))
}

fn sse_sender() -> &'static tokio::sync::broadcast::Sender<Value> {
    static SENDER: OnceLock<tokio::sync::broadcast::Sender<Value>> = OnceLock::new();
    SENDER.get_or_init(|| tokio::sync::broadcast::channel(128).0)
}

fn broadcast_event(event: &str, data: Value) {
    let _ = sse_sender().send(json!({ "event": event, "data": data }));
}

fn status_event_payload() -> Value {
    let modules = crate::module_manager().status();
    let active = modules.values().filter(|value| **value).count();
    json!({
        "timestamp": chrono::Utc::now().timestamp_millis(),
        "bot": crate::runtime::context().is_some(),
        "jdaStatus": jda_status(),
        "gatewayPing": crate::metrics::gateway_ping_ms(),
        "memoryPercent": 0,
        "modulesActive": active,
        "modulesTotal": modules.len(),
        "jobsRunning": stores::job_running(),
    })
}

fn events_stream() -> Response {
    let receiver = sse_sender().subscribe();
    let stream = futures::stream::unfold((0u64, receiver), |(counter, mut receiver)| async move {
        let (name, payload) = if counter == 0 {
            ("connected".to_string(), status_event_payload())
        } else {
            match tokio::time::timeout(Duration::from_secs(10), receiver.recv()).await {
                Ok(Ok(item)) => {
                    let name = item
                        .get("event")
                        .and_then(Value::as_str)
                        .unwrap_or("status")
                        .to_string();
                    let data = item.get("data").cloned().unwrap_or(Value::Null);
                    (name, data)
                }
                _ => ("status".to_string(), status_event_payload()),
            }
        };
        let event = Event::default().event(name).data(json_to_string(&payload));
        Some((
            Ok::<Event, std::convert::Infallible>(event),
            (counter + 1, receiver),
        ))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

// ------------------------------------------------------------------ appearance / me

fn handle_me(session: &Session, rest: &[&str], method: &Method, body: &Bytes) -> Response {
    let user_id = session.user_id.as_str();
    if rest.len() == 1 && rest[0] == "preferences" {
        match *method {
            Method::GET => {
                let (prefs, themes, revision) = stores::appearance_get(user_id);
                return ok(json!({
                    "preferences": prefs,
                    "revision": revision,
                    "themes": themes,
                }));
            }
            Method::PATCH => {
                let payload = match parse_body_object(body) {
                    Ok(value) => value,
                    Err(resp) => return resp,
                };
                let patch = payload
                    .get("patch")
                    .filter(|value| value.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let revision = if has_non_null(&payload, "revision") {
                    payload.get("revision").and_then(number_value)
                } else {
                    None
                };
                let (prefs, themes, conflict) =
                    stores::appearance_patch(user_id, &patch, revision);
                if conflict {
                    let current_revision = prefs.get("revision").and_then(Value::as_i64).unwrap_or(0);
                    return json_response(
                        StatusCode::CONFLICT,
                        json!({
                            "preferences": prefs,
                            "revision": current_revision,
                            "error": {
                                "code": "appearance_conflict",
                                "message": "Wygląd został zmieniony w innej sesji.",
                            },
                        }),
                    );
                }
                let current_revision = prefs.get("revision").and_then(Value::as_i64).unwrap_or(0);
                return ok(json!({
                    "preferences": prefs,
                    "revision": current_revision,
                    "themes": themes,
                }));
            }
            _ => return method_not_allowed(Some("GET, PATCH")),
        }
    }
    if rest.len() == 2 && rest[0] == "preferences" && rest[1] == "reset" {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        let (prefs, themes, revision) = stores::appearance_reset(user_id);
        return ok(json!({
            "preferences": prefs,
            "revision": revision,
            "themes": themes,
        }));
    }
    if rest.len() == 1 && rest[0] == "themes" {
        match *method {
            Method::GET => {
                return ok(json!({ "items": stores::appearance_themes(user_id) }));
            }
            Method::POST | Method::PATCH => {
                let payload = match parse_body_object(body) {
                    Ok(value) if value.is_object() => value,
                    Ok(_) => {
                        return error(
                            StatusCode::BAD_REQUEST,
                            "invalid_theme",
                            "Nieprawidłowy motyw.",
                        );
                    }
                    Err(resp) => return resp,
                };
                let mut payload = payload;
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("ownerId".into(), json!(user_id));
                }
                match stores::appearance_save_theme(user_id, &payload) {
                    Ok(saved) => return ok(saved),
                    Err(err) => {
                        return error(StatusCode::BAD_REQUEST, "validation_error", &err);
                    }
                }
            }
            _ => return method_not_allowed(Some("GET, POST, PATCH")),
        }
    }
    if rest.len() == 2 && rest[0] == "themes" {
        let id = rest[1];
        let valid = !id.is_empty()
            && id.len() <= 48
            && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
        if !valid {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_theme_id",
                "Nieprawidłowy identyfikator.",
            );
        }
        match *method {
            Method::PATCH => {
                if stores::appearance_find_theme(user_id, id).is_none() {
                    return error(
                        StatusCode::NOT_FOUND,
                        "theme_not_found",
                        "Nie znaleziono motywu.",
                    );
                }
                let mut payload = match parse_body_object(body) {
                    Ok(value) if value.is_object() => value,
                    Ok(_) => json!({}),
                    Err(resp) => return resp,
                };
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("id".into(), json!(id));
                    obj.insert("ownerId".into(), json!(user_id));
                }
                match stores::appearance_save_theme(user_id, &payload) {
                    Ok(saved) => return ok(saved),
                    Err(err) => {
                        return error(StatusCode::BAD_REQUEST, "validation_error", &err);
                    }
                }
            }
            Method::DELETE => {
                if !stores::appearance_delete_theme(user_id, id) {
                    return error(
                        StatusCode::NOT_FOUND,
                        "theme_not_found",
                        "Nie znaleziono motywu.",
                    );
                }
                return ok(json!({}));
            }
            _ => return method_not_allowed(Some("PATCH, DELETE")),
        }
    }
    error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono zasobu.")
}

fn guild_preferences(ctx: &GuildContext, method: &Method, body: &Bytes) -> Response {
    let guild_id = ctx.guild_id();
    let user_id = ctx.member_id();
    match *method {
        Method::GET => {
            let (prefs, revision) = stores::preference_get(&guild_id, &user_id);
            ok(json!({
                "preferences": prefs,
                "revision": revision,
            }))
        }
        Method::PATCH => {
            let payload = match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            };
            let Some(patch) = payload.get("patch").filter(|value| value.is_object()) else {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_patch",
                    "Brak obiektu zmian preferencji.",
                );
            };
            let revision = if has_non_null(&payload, "revision") {
                payload.get("revision").and_then(number_value)
            } else {
                None
            };
            let (prefs, next_revision, conflict) =
                stores::preference_patch(&guild_id, &user_id, patch, revision);
            if conflict {
                return json_response(
                    StatusCode::CONFLICT,
                    json!({
                        "preferences": prefs,
                        "revision": next_revision,
                        "error": {
                            "code": "preference_conflict",
                            "message": "Preferencje zostały zmienione w innej sesji.",
                        },
                    }),
                );
            }
            stores::preference_save();
            ok(json!({
                "preferences": prefs,
                "revision": next_revision,
            }))
        }
        _ => method_not_allowed(Some("GET, PATCH")),
    }
}

// ------------------------------------------------------------------ dashboard / analytics / search

fn dashboard(ctx: &GuildContext) -> Response {
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let guild_id = ctx.guild_id();
    let snapshot = web_analytics::snapshot(&guild_id, "today", None, None, Some(&ctx.member_id()), Some(guild));
    let category_id = crate::config_snapshot()
        .ticket_category
        .trim()
        .parse::<u64>()
        .ok()
        .map(serenity::all::ChannelId::new);
    let open_tickets = category_id
        .map(|category_id| {
            guild
                .viewable_channels
                .iter()
                .filter(|channel| channel.parent_id == Some(category_id))
                .count()
        })
        .unwrap_or(0);
    let active_giveaways = state().giveaways.read(|items| {
        items
            .values()
            .filter(|item| guild_channel(guild, &item.channel_id).is_some())
            .count()
    });
    let modules: Vec<Value> = crate::module_manager()
        .status()
        .iter()
        .map(|(name, active)| json!({ "name": name, "active": active }))
        .collect();
    ok(json!({
        "guildId": guild_id,
        "guildName": guild.name.to_string(),
        "members": guild.member_count.get(),
        "membersCached": guild.members.len(),
        "memberCacheComplete": guild.members.len() >= guild.member_count.get() as usize,
        "botOnline": crate::runtime::context().is_some(),
        "gatewayPing": crate::metrics::gateway_ping_ms(),
        "today": snapshot,
        "openTickets": open_tickets,
        "activeGiveaways": active_giveaways,
        "modules": modules,
    }))
}

async fn system_logs(session: &Session, query: &HashMap<String, String>, grouped: bool) -> Response {
    let Some(ctx) = any_member(session).await else {
        return forbidden();
    };
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let level = q(query, "level", "");
    let module = q(query, "module", "");
    let search = q(query, "q", "");
    let limit = clamp_i64(q_int(query, "limit", 200), 1, 500) as usize;
    if grouped {
        ok(json!({ "items": crate::logging::grouped_logs(level, module, search, limit) }))
    } else {
        ok(json!({ "items": crate::logging::recent_logs(level, module, search, limit) }))
    }
}

fn dashboard_widgets(ctx: &GuildContext) -> Response {
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let guild_id = ctx.guild_id();
    let now = now();
    let today = web_analytics::snapshot(&guild_id, "today", None, None, Some(&ctx.member_id()), Some(guild));
    let economy = crate::storage::economy::dashboard_data(&guild_id);
    let progression = crate::storage::progression::dashboard_data(&guild_id);
    let process = crate::utils::sysinfo::stats();
    let metrics = crate::metrics::snapshot();
    let modules_map = crate::module_manager().status();
    let modules: Vec<Value> = modules_map.iter().map(|(name, active)| json!({ "name": name, "active": active })).collect();
    let active_modules = modules_map.values().filter(|active| **active).count();
    let warnings_count = state().warnings.read(|map| map.values().map(|values| values.len() as i64).sum::<i64>());
    let recent_audit: Vec<Value> = stores::audit_list(Some(&guild_id), 10, 0)
        .into_iter()
        .map(|entry| json!({
            "id": str_of(&entry, "id", ""),
            "action": str_of(&entry, "action", ""),
            "module": str_of(&entry, "module", ""),
            "actorId": str_of(&entry, "actorId", ""),
            "target": str_of(&entry, "target", ""),
            "timestamp": i64_of(&entry, "timestamp", 0),
        }))
        .collect();
    let giveaways: Vec<Value> = state().giveaways.read(|map| {
        map.iter()
            .filter(|(_, item)| guild_channel(guild, &item.channel_id).is_some())
            .take(5)
            .map(|(id, item)| json!({
                "id": id,
                "prize": item.prize,
                "channelId": item.channel_id,
                "participants": item.participants.len(),
                "endUnix": item.end_unix,
            }))
            .collect()
    });
    let mut popular_characters = Vec::new();
    if let Some(conn) = crate::storage::collection::shared_connection() {
        let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut stmt) = guard.prepare("SELECT character_id,name,series,rarity,favourites,value FROM characters ORDER BY favourites DESC LIMIT 5") {
            if let Ok(rows) = stmt.query_map([], |row| Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "name": row.get::<_, String>(1)?,
                "series": row.get::<_, String>(2)?,
                "rarity": row.get::<_, String>(3)?,
                "favourites": row.get::<_, i64>(4)?,
                "value": row.get::<_, i64>(5)?,
            }))) {
                popular_characters.extend(rows.flatten());
            }
        }
    }
    let recent_errors = crate::logging::recent_logs("ERROR", "", "", 8);
    let commands_total = metrics.get("commandsTotal").and_then(Value::as_u64).unwrap_or(0);
    let events_total = metrics.get("eventsTotal").and_then(Value::as_u64).unwrap_or(0);
    let command_errors = metrics.get("commandErrors").and_then(Value::as_u64).unwrap_or(0);
    let event_errors = metrics.get("eventErrors").and_then(Value::as_u64).unwrap_or(0);
    let open_tickets = crate::config_snapshot()
        .ticket_category
        .trim()
        .parse::<u64>()
        .ok()
        .map(serenity::all::ChannelId::new)
        .map(|category_id| guild.viewable_channels.iter().filter(|channel| channel.parent_id == Some(category_id)).count() as i64)
        .unwrap_or(0);
    ok(json!({
        "generatedAt": now,
        "guild": {
            "id": guild_id,
            "name": guild.name.to_string(),
            "icon": guild.icon_url(),
            "members": guild.member_count.get(),
            "membersCached": guild.members.len(),
            "channels": guild.viewable_channels.len(),
            "roles": guild.roles.len(),
        },
        "today": today,
        "economy": economy.get("stats").cloned().unwrap_or(json!({})),
        "progression": {
            "auctions": progression.get("auctions").and_then(|v| v.get("stats")).cloned().unwrap_or(json!({})),
            "quests": progression.get("quests").and_then(|v| v.get("stats")).cloned().unwrap_or(json!({})),
            "inventory": progression.get("inventory").and_then(|v| v.get("stats")).cloned().unwrap_or(json!({})),
            "questAnalytics": progression.get("quests").and_then(|v| v.get("analytics")).cloned().unwrap_or(json!({})),
        },
        "moderation": { "warnings": warnings_count, "openTickets": open_tickets },
        "system": {
            "online": crate::runtime::context().is_some(),
            "uptimeMs": process_uptime_ms(),
            "cpuPercent": (process.cpu_percent * 10.0).round() / 10.0,
            "memoryUsed": process.memory_used,
            "memoryTotal": process.memory_total,
            "threads": process.threads,
            "gatewayPing": crate::metrics::gateway_ping_ms(),
            "renderActive": crate::metrics::render_active(),
            "renderPending": crate::metrics::render_pending(),
            "commandsTotal": commands_total,
            "eventsTotal": events_total,
            "errors": command_errors + event_errors,
            "modulesActive": active_modules,
            "modulesTotal": modules_map.len(),
            "jobsRunning": stores::job_running(),
            "jobsTotal": stores::job_total(),
        },
        "modules": modules,
        "popularCharacters": popular_characters,
        "scheduledGiveaways": giveaways,
        "recentAudit": recent_audit,
        "recentErrors": recent_errors,
    }))
}

fn activity_filter_allowed(entry: &Value, module: &str, category: &str, term: &str, user_id: &str) -> bool {
    if !category.is_empty() && entry.get("category").and_then(Value::as_str) != Some(category) {
        return false;
    }
    if !module.is_empty() {
        let entry_module = entry.get("module").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let entry_category = entry.get("category").and_then(Value::as_str).unwrap_or("").to_lowercase();
        if entry_module != module && entry_category != module {
            return false;
        }
    }
    if !user_id.is_empty() {
        let matches_user = ["userId", "actorId"].iter().any(|key| entry.get(*key).and_then(Value::as_str) == Some(user_id));
        if !matches_user {
            return false;
        }
    }
    if !term.is_empty() {
        let blob = format!(
            "{} {} {} {} {}",
            entry.get("title").and_then(Value::as_str).unwrap_or(""),
            entry.get("detail").and_then(Value::as_str).unwrap_or(""),
            entry.get("module").and_then(Value::as_str).unwrap_or(""),
            entry.get("userId").and_then(Value::as_str).unwrap_or(""),
            entry.get("actorId").and_then(Value::as_str).unwrap_or("")
        )
        .to_lowercase();
        if !blob.contains(term) {
            return false;
        }
    }
    true
}

fn guild_activity(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    let can_audit = ctx.has(security::AUDIT_VIEW);
    let can_economy = ctx.has(security::COMMANDS_MANAGE) || ctx.has(security::SYSTEM_VIEW);
    let can_moderation = ctx.has(security::MODERATION_VIEW);
    let can_dashboard = ctx.has(security::DASHBOARD_VIEW);
    if !can_audit && !can_economy && !can_moderation && !can_dashboard {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let limit = clamp_i64(q_int(query, "limit", 100), 1, 300) as usize;
    let module = q(query, "module", "").to_lowercase();
    let category = q(query, "category", "").to_lowercase();
    let term = q(query, "q", "").trim().to_lowercase();
    let user_id = q(query, "userId", "").trim().to_string();
    let from = q_int(query, "from", 0);
    let to = q_int(query, "to", 0);
    let mut events: Vec<Value> = Vec::new();
    if can_audit || can_dashboard {
        for entry in stores::audit_list(Some(&guild_id), 300, 0) {
            let timestamp = i64_of(&entry, "timestamp", 0);
            events.push(json!({
                "id": format!("audit:{}", str_of(&entry, "id", "")),
                "category": "audit",
                "module": str_of(&entry, "module", "system"),
                "type": str_of(&entry, "action", "audit"),
                "title": str_of(&entry, "action", "Akcja administracyjna"),
                "detail": format!("{} {}", str_of(&entry, "target", ""), str_of(&entry, "reason", "")).trim().to_string(),
                "actorId": str_of(&entry, "actorId", ""),
                "userId": str_of(&entry, "target", ""),
                "timestamp": timestamp,
                "link": null,
            }));
        }
    }
    if can_moderation {
        let warnings: Vec<Value> = state().warnings.read(|map| {
            let mut list = Vec::new();
            for (user_id, entries) in map.iter().take(500) {
                for (index, item) in entries.iter().enumerate().take(50) {
                    list.push(json!({
                        "id": format!("warning:{user_id}:{index}"),
                        "category": "moderation",
                        "module": "moderation",
                        "type": "warning",
                        "title": "Ostrzeżenie",
                        "detail": item.reason,
                        "actorId": item.moderator,
                        "userId": user_id,
                        "timestamp": item.at,
                        "link": format!("users/{user_id}"),
                    }));
                }
            }
            list
        });
        events.extend(warnings);
    }
    if can_economy {
        if let Some(conn) = crate::storage::collection::shared_connection() {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            if let Ok(mut stmt) = guard.prepare("SELECT id,user_id,amount,kind,module,reason,created_at FROM economy_transactions WHERE guild_id=?1 ORDER BY created_at DESC LIMIT 200") {
                if let Ok(rows) = stmt.query_map(rusqlite::params![guild_id], |row| {
                    let id: String = row.get(0)?;
                    let amount: i64 = row.get(2)?;
                    Ok(json!({
                        "id": format!("economy:{id}"),
                        "category": "economy",
                        "module": "economy",
                        "type": row.get::<_, String>(3)?,
                        "title": format!("Transakcja: {} {}", if amount >= 0 { "+" } else { "" }, amount),
                        "detail": row.get::<_, String>(5)?,
                        "userId": row.get::<_, String>(1)?,
                        "actorId": row.get::<_, String>(1)?,
                        "timestamp": row.get::<_, i64>(6)?,
                        "link": null,
                    }))
                }) {
                    events.extend(rows.flatten());
                }
            }
            if let Ok(mut stmt) = guard.prepare("SELECT id,user_id,definition_id,amount,kind,module,reason,created_at FROM inventory_transactions WHERE guild_id=?1 ORDER BY id DESC LIMIT 150") {
                if let Ok(rows) = stmt.query_map(rusqlite::params![guild_id], |row| {
                    let id: i64 = row.get(0)?;
                    Ok(json!({
                        "id": format!("inventory:{id}"),
                        "category": "inventory",
                        "module": "inventory",
                        "type": row.get::<_, String>(4)?,
                        "title": format!("Ekwipunek: {} x{}", row.get::<_, String>(2)?, row.get::<_, i64>(3)?),
                        "detail": row.get::<_, String>(6)?,
                        "userId": row.get::<_, String>(1)?,
                        "actorId": row.get::<_, String>(1)?,
                        "timestamp": row.get::<_, i64>(7)?,
                        "link": null,
                    }))
                }) {
                    events.extend(rows.flatten());
                }
            }
            if let Ok(mut stmt) = guard.prepare("SELECT auction_id,seller_id,winner_id,final_price,fee,seller_amount,status,created_at FROM auction_settlements WHERE guild_id=?1 ORDER BY id DESC LIMIT 100") {
                if let Ok(rows) = stmt.query_map(rusqlite::params![guild_id], |row| {
                    let auction_id: String = row.get(0)?;
                    let status: String = row.get(6)?;
                    Ok(json!({
                        "id": format!("auction:{auction_id}"),
                        "category": "auction",
                        "module": "auctions",
                        "type": status,
                        "title": format!("Aukcja {auction_id}: {status}"),
                        "detail": format!("cena {} • prowizja {}", row.get::<_, i64>(3)?, row.get::<_, i64>(4)?),
                        "sellerId": row.get::<_, String>(1)?,
                        "userId": row.get::<_, String>(1)?,
                        "actorId": row.get::<_, String>(1)?,
                        "timestamp": row.get::<_, i64>(7)?,
                        "link": null,
                    }))
                }) {
                    events.extend(rows.flatten());
                }
            }
            if let Ok(mut stmt) = guard.prepare("SELECT guild_id,user_id,period_key,kind,ref,claimed_at FROM quest_reward_claims WHERE guild_id=?1 ORDER BY claimed_at DESC LIMIT 100") {
                if let Ok(rows) = stmt.query_map(rusqlite::params![guild_id], |row| {
                    let kind: String = row.get(3)?;
                    let reference: String = row.get(4)?;
                    Ok(json!({
                        "id": format!("quest:{kind}:{reference}"),
                        "category": "quests",
                        "module": "quests",
                        "type": kind,
                        "title": format!("Nagroda zadania: {kind}"),
                        "detail": format!("okres {} • {}", row.get::<_, String>(2)?, reference),
                        "userId": row.get::<_, String>(1)?,
                        "actorId": row.get::<_, String>(1)?,
                        "timestamp": row.get::<_, i64>(5)?,
                        "link": null,
                    }))
                }) {
                    events.extend(rows.flatten());
                }
            }
        }
    }
    events.retain(|entry| {
        let ts = entry.get("timestamp").and_then(Value::as_i64).unwrap_or(0);
        (from <= 0 || ts >= from) && (to <= 0 || ts <= to) && activity_filter_allowed(entry, &module, &category, &term, &user_id)
    });
    events.sort_by_key(|entry| std::cmp::Reverse(entry.get("timestamp").and_then(Value::as_i64).unwrap_or(0)));
    let total = events.len();
    events.truncate(limit);
    let mut categories = vec!["audit", "economy", "inventory", "auction", "quests"];
    if can_moderation { categories.push("moderation"); }
    ok(json!({ "items": events, "total": total, "limit": limit, "categories": categories }))
}

fn infer_schema_type(key: &str, value: &Value) -> &'static str {
    let lower = key.to_lowercase();
    if lower.contains("channel") { return "discord_channel"; }
    if lower.contains("role") { return "discord_role"; }
    if lower.contains("user") && !lower.contains("allow-other-user") { return "discord_user"; }
    if lower.contains("color") || lower.contains("colour") { return "color"; }
    if lower.contains("percent") { return "percentage"; }
    match value {
        Value::Bool(_) => "boolean",
        Value::Number(_) => {
            if lower.contains("seconds") || lower.contains("minutes") || lower.contains("hours") || lower.contains("days") || lower.contains("interval") || lower.contains("retention") || lower.contains("cooldown") || lower.contains("ttl") {
                "duration"
            } else {
                "number"
            }
        }
        Value::Array(_) => "list",
        Value::Object(_) => "object",
        _ => "string",
    }
}

fn humanize_config_key(key: &str) -> String {
    let last = key.rsplit('.').next().unwrap_or(key).replace(['_', '-'], " ");
    let mut chars = last.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => key.to_string(),
    }
}

fn describe_config_key(module: &str, key: &str, label: &str) -> String {
    let lower = key.to_lowercase();
    if lower.contains("cooldown") { return "Opóźnienie (cooldown) między kolejnymi akcjami lub nagrodami.".into(); }
    if lower.contains("channel") { return "Identyfikator kanału Discord używanego przez moduł.".into(); }
    if lower.contains("role") { return "Identyfikator roli Discord używanej przez moduł.".into(); }
    if lower.contains("retention") { return "Okres przechowywania danych w dniach.".into(); }
    if lower.contains("enabled") { return "Włącza lub wyłącza daną funkcję modułu.".into(); }
    if lower.contains("limit") || lower.contains("max") { return "Maksymalny limit konfigurowany dla modułu.".into(); }
    if lower.contains("token") || lower.contains("secret") || lower.contains("password") { return "Wartość wrażliwa — edycja przez panel jest zablokowana.".into(); }
    format!("Ustawienie modułu {module}: {label}.")
}

fn flatten_default_config() -> Map<String, Value> {
    let mut out = Map::new();
    if let Ok(parsed) = toml::from_str::<toml::Value>(include_str!("../../resources/config.toml"))
        && let Ok(value) = serde_json::to_value(parsed)
    {
        flatten_config(&value, "", &mut out);
    }
    out
}

fn config_restart_required(key: &str) -> bool {
    let lower = key.to_lowercase();
    lower == "web.host"
        || lower == "web.port"
        || lower == "web.public-url"
        || lower.starts_with("web.oauth")
        || lower.starts_with("web.auth")
        || lower == "bot.token"
}

fn config_excluded_reason(key: &str) -> Option<&'static str> {
    let lower = key.to_lowercase();
    if lower.contains("token") || lower.contains("secret") || lower.contains("password") {
        return Some("Sekret / token — edycja poza panelem (zmienna środowiskowa lub plik konfiguracyjny)");
    }
    if lower.starts_with("web.oauth") || lower.starts_with("web.auth") {
        return Some("Konfiguracja uwierzytelniania/OAuth2 wymaga restartu i jest zarządzana poza panelem");
    }
    None
}

fn config_bounds(key: &str, value: &Value) -> Option<(Option<i64>, Option<i64>)> {
    let lower = key.to_lowercase();
    let last = lower.rsplit('.').next().unwrap_or(&lower);
    if last == "port" {
        return Some((Some(1), Some(65535)));
    }
    if last == "hour" {
        return Some((Some(0), Some(23)));
    }
    if last == "minute" {
        return Some((Some(0), Some(59)));
    }
    if last == "day" {
        return Some((Some(1), Some(31)));
    }
    if last.contains("percent") {
        return Some((Some(0), Some(100)));
    }
    if matches!(value, Value::Number(_)) {
        if last.contains("x-min-members") || last.contains("min-members") {
            return Some((Some(1), Some(1000)));
        }
        if last.contains("xp") || last.contains("reward") || last.contains("limit") || last.contains("cap") {
            return Some((Some(0), None));
        }
        if last.contains("cooldown") || last.contains("interval") || last.contains("retention") || last.contains("duration") || last.contains("seconds") || last.contains("days") || last.contains("hours") || last.contains("minutes") {
            return Some((Some(0), Some(31_536_000)));
        }
        return Some((None, None));
    }
    None
}

pub(crate) fn schema_entries_for_values(module: &str, target: &str, current: &Value, default: &Value, changed_only: bool) -> Vec<Value> {
    let mut current_flat = Map::new();
    let mut default_flat = Map::new();
    flatten_config(current, "", &mut current_flat);
    flatten_config(default, "", &mut default_flat);
    let mut keys: Vec<String> = current_flat.keys().cloned().collect();
    keys.sort();
    let mut items = Vec::new();
    for key in keys {
        let current_value = current_flat.get(&key).cloned().unwrap_or(Value::Null);
        let default_value = default_flat.get(&key).cloned().unwrap_or(Value::Null);
        let changed = current_value != default_value;
        if changed_only && !changed { continue; }
        let label = humanize_config_key(&key);
        let key_module = if module.is_empty() { key.split('.').next().unwrap_or("config").to_string() } else { module.to_string() };
        let schema_type = infer_schema_type(&key, &current_value);
        let description = describe_config_key(&key_module, &key, &label);
        let lower = key.to_lowercase();
        let immutable = lower.contains("token") || lower.contains("secret") || lower.contains("password") || lower.starts_with("web.oauth") || lower.starts_with("web.auth");
        let excluded_reason = if target == "config" {
            config_excluded_reason(&key)
        } else {
            None
        };
        let editable = !immutable && (target != "config" || editable_config_key(&key)) && excluded_reason.is_none();
        let restart_required = target == "config" && config_restart_required(&key);
        let bounds = config_bounds(&key, &current_value);
        let redacted = target == "config" && !editable && excluded_reason.is_some();
        let displayed_current = if redacted {
            Value::String("***".into())
        } else {
            current_value
        };
        let mut entry = json!({
            "id": format!("{target}:{key}"),
            "key": key,
            "module": key_module,
            "category": key.split('.').next().unwrap_or(&key_module),
            "target": target,
            "label": label,
            "description": description,
            "type": schema_type,
            "current": displayed_current,
            "default": default_value,
            "changed": changed,
            "editable": editable,
            "immutable": immutable,
            "redacted": redacted,
            "excludedReason": excluded_reason,
            "restartRequired": restart_required,
            "requiresDiscordSync": false,
            "min": bounds.and_then(|(min, _)| min),
            "max": bounds.and_then(|(_, max)| max),
            "requires": [],
        });
        if lower.ends_with("auth-mode") || lower.ends_with("log-level") || lower.ends_with("deploy-env") || lower.ends_with("reset-timezone") || lower.ends_with("timezone") {
            let options = match () {
                _ if lower.ends_with("auth-mode") => json!(["discord", "password", "hybrid"]),
                _ if lower.ends_with("log-level") => json!(["trace", "debug", "info", "warn", "error"]),
                _ if lower.ends_with("deploy-env") => json!(["production", "staging", "development"]),
                _ => json!([]),
            };
            entry["options"] = options;
        }
        items.push(entry);
    }
    items
}

pub(crate) fn config_coverage_report(guild_id: &str) -> Value {
    let items = config_schema_entries(guild_id);
    let mut modules: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
    let mut excluded = Vec::new();
    let mut missing_defaults = 0usize;
    let mut requires_restart = 0usize;
    let mut editable = 0usize;
    let mut available = 0usize;
    let mut changed = 0usize;
    let mut total = 0usize;
    for item in &items {
        total += 1;
        let module = item.get("module").and_then(Value::as_str).unwrap_or("config").to_string();
        let key = item.get("key").and_then(Value::as_str).unwrap_or("").to_string();
        let is_editable = item.get("editable").and_then(Value::as_bool).unwrap_or(false);
        let restart = item.get("restartRequired").and_then(Value::as_bool).unwrap_or(false);
        let is_changed = item.get("changed").and_then(Value::as_bool).unwrap_or(false);
        let missing_default = item.get("default").is_none_or(Value::is_null);
        if is_editable { editable += 1; }
        available += 1;
        if restart { requires_restart += 1; }
        if is_changed { changed += 1; }
        if missing_default { missing_defaults += 1; }
        if let Some(reason) = item.get("excludedReason").and_then(Value::as_str) {
            excluded.push(json!({
                "key": key,
                "module": module.clone(),
                "target": item.get("target").cloned().unwrap_or(Value::Null),
                "reason": reason,
                "requiresRestart": restart,
            }));
        }
        let entry = modules.entry(module.clone()).or_insert_with(|| json!({
            "module": "",
            "registered": 0,
            "availableInDashboard": 0,
            "editable": 0,
            "requiresRestart": 0,
            "excluded": 0,
            "withoutUi": 0,
            "invalid": 0,
            "missingDefaults": 0,
            "changed": 0,
            "validationIssues": [],
        }));
        if let Some(map) = entry.as_object_mut() {
            let bump = |map: &mut Map<String, Value>, field: &str, amount: i64| {
                let current = map.get(field).and_then(Value::as_i64).unwrap_or(0) + amount;
                map.insert(field.to_string(), json!(current));
            };
            map.insert("module".into(), json!(module));
            bump(map, "registered", 1);
            bump(map, "availableInDashboard", 1);
            if is_editable { bump(map, "editable", 1); }
            if restart { bump(map, "requiresRestart", 1); }
            if item.get("excludedReason").is_some_and(|reason| !reason.is_null()) { bump(map, "excluded", 1); }
            if missing_default { bump(map, "missingDefaults", 1); }
            if is_changed { bump(map, "changed", 1); }
        }
    }
    let mut validation_issues: Vec<Value> = Vec::new();
    let mut add_issues = |module: &str, issues: Vec<String>| {
        if issues.is_empty() {
            return;
        }
        if let Some(entry) = modules.get_mut(module).and_then(Value::as_object_mut) {
            entry.insert("invalid".into(), json!(issues.len()));
            entry.insert("validationIssues".into(), json!(issues.clone()));
        }
        for issue in issues {
            validation_issues.push(json!({ "module": module, "message": issue }));
        }
    };
    add_issues("config", crate::config_snapshot().validate());
    add_issues("economy", crate::storage::economy::get_settings(guild_id).validate());
    add_issues("collection", crate::storage::collection::get_settings(guild_id).validate());
    let module_list: Vec<Value> = modules.into_values().collect();
    let invalid_entries: usize = module_list
        .iter()
        .filter_map(|item| item.get("invalid").and_then(Value::as_u64))
        .sum::<u64>() as usize;
    let excluded_count = excluded.len();
    let without_ui = total.saturating_sub(available);
    let coverage_percent = if total == 0 {
        100.0
    } else {
        (((total.saturating_sub(without_ui + missing_defaults)) as f64) * 1000.0 / total as f64).round() / 10.0
    };
    json!({
        "generatedAt": now(),
        "guildId": guild_id,
        "summary": {
            "modules": module_list.len(),
            "registered": total,
            "availableInDashboard": available,
            "editable": editable,
            "excludedWithReason": excluded_count,
            "requiresRestart": requires_restart,
            "withoutUi": without_ui,
            "missingDefaults": missing_defaults,
            "invalidEntries": invalid_entries,
            "changed": changed,
            "coveragePercent": coverage_percent,
            "allSafeSettingsAvailable": without_ui == 0 && missing_defaults == 0,
        },
        "modules": module_list,
        "excluded": excluded,
        "validationIssues": validation_issues,
    })
}

pub(crate) fn config_all_settings_value() -> Value {
    let snapshot = state().config.snapshot();
    let mut flattened = Map::new();
    flatten_config(&snapshot, "", &mut flattened);
    Value::Object(flattened)
}

pub(crate) fn config_schema_entries(guild_id: &str) -> Vec<Value> {
    let current = config_all_settings_value();
    let mut defaults = Map::new();
    for (key, value) in flatten_default_config() {
        defaults.insert(key, value);
    }
    let default_value = Value::Object(defaults);
    let mut items = schema_entries_for_values("", "config", &current, &default_value, false);
    let modules: [(&str, &str, Value, Value); 5] = [
        (
            "economy",
            "economy",
            serde_json::to_value(crate::storage::economy::get_settings(guild_id)).unwrap_or(json!({})),
            serde_json::to_value(crate::storage::economy::EconomySettings::default()).unwrap_or(json!({})),
        ),
        (
            "anime_collection",
            "collection",
            serde_json::to_value(crate::storage::collection::get_settings(guild_id)).unwrap_or(json!({})),
            serde_json::to_value(crate::storage::collection::CollectionSettings::default()).unwrap_or(json!({})),
        ),
        (
            "auctions",
            "auction",
            serde_json::to_value(crate::storage::progression::auction_settings(guild_id)).unwrap_or(json!({})),
            serde_json::to_value(crate::storage::progression::AuctionSettings::default()).unwrap_or(json!({})),
        ),
        (
            "quests",
            "quests",
            serde_json::to_value(crate::storage::progression::quest_settings(guild_id)).unwrap_or(json!({})),
            serde_json::to_value(crate::storage::progression::QuestSettings::default()).unwrap_or(json!({})),
        ),
        (
            "effects",
            "effects",
            serde_json::to_value(crate::storage::progression::effect_settings(guild_id)).unwrap_or(json!({})),
            serde_json::to_value(crate::storage::progression::EffectSettings::default()).unwrap_or(json!({})),
        ),
    ];
    for (module, target, current, default) in modules {
        items.extend(schema_entries_for_values(module, target, &current, &default, false));
    }
    items
}

fn record_config_version(guild_id: &str, actor_id: &str, module: &str, before: &Value, after: &Value, reason: &str) {
    let version = versioning::record(guild_id, actor_id, module, before, after, reason);
    if version > 0 {
        stores::audit_record(
            guild_id,
            actor_id,
            "config.version",
            module,
            Some(&format!("v{version}")),
            None,
            Some(reason),
            Some("success"),
            (!reason.trim().is_empty()).then_some(reason),
        );
        broadcast_event("config.updated", json!({ "guildId": guild_id, "module": module, "version": version }));
    }
}

fn restore_config_version(ctx: &GuildContext, module: &str, snapshot: &Value, keys: &[String], reason: &str) -> Result<Vec<Value>, String> {
    let guild_id = ctx.guild_id();
    let actor = ctx.member_id();
    match module {
        "config" => {
            let current = config_settings_value();
            let allowed: std::collections::HashSet<String> = config_schema_entries(&guild_id)
                .into_iter()
                .filter(|entry| entry.get("target").and_then(Value::as_str) == Some("config") && entry.get("editable").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(|entry| entry.get("key").and_then(Value::as_str).map(str::to_string))
                .collect();
            let mut candidate = current.as_object().cloned().unwrap_or_default();
            if let Some(map) = snapshot.as_object() {
                for (key, value) in map {
                    if !allowed.contains(key) || !editable_config_key(key) { continue; }
                    if !keys.is_empty() && !keys.contains(key) { continue; }
                    candidate.insert(key.clone(), value.clone());
                }
            }
            let candidate = Value::Object(candidate);
            let changes = versioning::diff(&current, &candidate);
            if changes.is_empty() { return Ok(changes); }
            for change in &changes {
                if let Some(key) = change.get("key").and_then(Value::as_str)
                    && let Some(value) = candidate.get(key)
                {
                    state().config.set(key, value.clone());
                }
            }
            state().config.save();
            state().reload_settings();
            let after = config_settings_value();
            record_config_version(&guild_id, &actor, "config", &current, &after, reason);
            Ok(changes)
        }
        "economy" => {
            let before = serde_json::to_value(crate::storage::economy::get_settings(&guild_id)).unwrap_or(json!({}));
            let settings: crate::storage::economy::EconomySettings = serde_json::from_value(snapshot.clone()).map_err(|e| format!("Nieprawidłowy snapshot ekonomii: {e}"))?;
            crate::storage::economy::save_settings(&guild_id, &settings).map_err(|e| e.to_string())?;
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &actor, "economy", &before, &after, reason);
            Ok(versioning::diff(&before, &after))
        }
        "collection" => {
            let before = serde_json::to_value(crate::storage::collection::get_settings(&guild_id)).unwrap_or(json!({}));
            let settings: crate::storage::collection::CollectionSettings = serde_json::from_value(snapshot.clone()).map_err(|e| format!("Nieprawidłowy snapshot kolekcji: {e}"))?;
            crate::storage::collection::save_settings(&guild_id, &settings)?;
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &actor, "collection", &before, &after, reason);
            Ok(versioning::diff(&before, &after))
        }
        "auctions" => {
            let before = serde_json::to_value(crate::storage::progression::auction_settings(&guild_id)).unwrap_or(json!({}));
            let settings: crate::storage::progression::AuctionSettings = serde_json::from_value(snapshot.clone()).map_err(|e| format!("Nieprawidłowy snapshot aukcji: {e}"))?;
            crate::storage::progression::save_auction_settings(&guild_id, &settings)?;
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &actor, "auctions", &before, &after, reason);
            Ok(versioning::diff(&before, &after))
        }
        "quests" => {
            let before = serde_json::to_value(crate::storage::progression::quest_settings(&guild_id)).unwrap_or(json!({}));
            let settings: crate::storage::progression::QuestSettings = serde_json::from_value(snapshot.clone()).map_err(|e| format!("Nieprawidłowy snapshot zadań: {e}"))?;
            crate::storage::progression::save_quest_settings(&guild_id, &settings)?;
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &actor, "quests", &before, &after, reason);
            Ok(versioning::diff(&before, &after))
        }
        "effects" => {
            let before = serde_json::to_value(crate::storage::progression::effect_settings(&guild_id)).unwrap_or(json!({}));
            let settings: crate::storage::progression::EffectSettings = serde_json::from_value(snapshot.clone()).map_err(|e| format!("Nieprawidłowy snapshot efektów: {e}"))?;
            crate::storage::progression::save_effect_settings(&guild_id, &settings)?;
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &actor, "effects", &before, &after, reason);
            Ok(versioning::diff(&before, &after))
        }
        other => Err(format!("Nieobsługiwany moduł konfiguracji: {other}")),
    }
}

async fn economy_api(ctx: &GuildContext, method: &Method, body: &Bytes) -> Response {
    if !ctx.has(security::COMMANDS_MANAGE) && !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    match *method {
        Method::GET => ok(crate::storage::economy::dashboard_data(&guild_id)),
        Method::PATCH | Method::POST => {
            let payload = match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            };
            let reason = payload.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
            let value = payload.get("settings").cloned().unwrap_or(payload);
            let settings: crate::storage::economy::EconomySettings = match serde_json::from_value(value) {
                Ok(settings) => settings,
                Err(err) => return error(StatusCode::BAD_REQUEST, "bad_settings", &format!("Nieprawidłowa konfiguracja: {err}")),
            };
            let before = serde_json::to_value(crate::storage::economy::get_settings(&guild_id)).unwrap_or(json!({}));
            if let Err(err) = crate::storage::economy::save_settings(&guild_id, &settings) {
                return error(StatusCode::BAD_REQUEST, "bad_settings", &err.to_string());
            }
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &ctx.member_id(), "economy", &before, &after, &reason);
            crate::storage::economy::audit(&guild_id, &ctx.member_id(), "settings_update", "economy_settings", "Zmiana konfiguracji ekonomii przez dashboard", &reason, chrono::Utc::now().timestamp());
            ok(json!({"ok": true, "settings": settings}))
        }
        _ => method_not_allowed(Some("GET, PATCH")),
    }
}

async fn progression_api(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::COMMANDS_MANAGE) && !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let actor = ctx.member_id();
    let now = chrono::Utc::now().timestamp();
    let payload = || -> Result<Value, Response> {
        match parse_body_object(body) {
            Ok(v) => Ok(v),
            Err(resp) => Err(resp),
        }
    };
    let bad = |err: String| error(StatusCode::BAD_REQUEST, "bad_request", &err);
    match (method, rest) {
        (&Method::GET, []) => {
            let mut data = crate::storage::progression::dashboard_data(&guild_id);
            if let Some(obj) = data.as_object_mut() {
                obj.insert("effectSettings".into(), serde_json::to_value(crate::storage::progression::effect_settings(&guild_id)).unwrap_or(json!({})));
                obj.insert("bundles".into(), serde_json::to_value(crate::storage::progression::reward_bundles(&guild_id)).unwrap_or(json!([])));
                obj.insert("schedules".into(), serde_json::to_value(crate::storage::progression::quest_schedules(&guild_id)).unwrap_or(json!([])));
            }
            ok(data)
        }
        (&Method::GET, ["inventory"]) => {
            let search = query.get("search").map(String::as_str).unwrap_or("");
            let item_type = query.get("type").map(String::as_str).unwrap_or("");
            let rarity = query.get("rarity").map(String::as_str).unwrap_or("");
            let status = query.get("status").map(String::as_str).unwrap_or("");
            let sort = query.get("sort").map(String::as_str).unwrap_or("rarity");
            let page = query.get("page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let page_size = query.get("pageSize").and_then(|v| v.parse::<usize>().ok()).unwrap_or(25).clamp(5, 100);
            let mut defs = crate::storage::progression::definitions(&guild_id, search);
            defs.retain(|d| (item_type.is_empty() || d.item_type == item_type)
                && (rarity.is_empty() || d.rarity == rarity)
                && (status.is_empty() || (status == "active" && d.active) || (status == "archived" && !d.active)));
            match sort {
                "name" => defs.sort_by(|a, b| a.name.cmp(&b.name)),
                "price" => defs.sort_by_key(|d| std::cmp::Reverse(d.base_price)),
                "type" => defs.sort_by(|a, b| a.item_type.cmp(&b.item_type)),
                _ => {}
            }
            let total = defs.len();
            let items: Vec<Value> = defs.into_iter().skip(page * page_size).take(page_size).map(|d| json!({
                "id": d.id, "name": d.name, "description": d.description, "category": d.category, "itemType": d.item_type,
                "rarity": d.rarity, "image": d.image, "emoji": d.emoji, "maxStack": d.max_stack, "basePrice": d.base_price,
                "sellable": d.sellable, "tradeable": d.tradeable, "auctionable": d.auctionable, "usable": d.usable,
                "equippable": d.equippable, "removable": d.removable, "expiresSeconds": d.expires_seconds,
                "requirements": d.requirements, "effects": d.effects, "metadata": d.metadata, "active": d.active, "version": d.version
            })).collect();
            ok(json!({"items": items, "total": total, "page": page, "pageSize": page_size}))
        }
        (&Method::POST, ["items"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let def: crate::storage::progression::ItemDefinition = match serde_json::from_value(body) {
                Ok(d) => d, Err(err) => return bad(format!("Nieprawidłowa definicja przedmiotu: {err}")),
            };
            if let Err(err) = crate::storage::progression::validate_definition(&def) { return bad(err); }
            match crate::storage::progression::save_definition(&guild_id, &def, now) {
                Ok(saved) => {
                    crate::storage::economy::audit(&guild_id, &actor, "item_definition_save", &saved.id, "Zapis definicji przedmiotu przez dashboard", &format!("wersja={}", saved.version), now);
                    ok(json!({"ok": true, "item": saved}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["items", id, "archive"]) => {
            match crate::storage::progression::archive_definition(&guild_id, id, now) {
                Ok(()) => {
                    crate::storage::economy::audit(&guild_id, &actor, "item_definition_archive", id, "Archiwizacja przedmiotu", "", now);
                    ok(json!({"ok": true}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["items", id, "duplicate"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let new_id = body.get("newId").and_then(Value::as_str).unwrap_or("").trim();
            if new_id.is_empty() { return bad("Podaj nowe ID przedmiotu.".into()); }
            match crate::storage::progression::duplicate_definition(&guild_id, id, new_id, now) {
                Ok(saved) => {
                    crate::storage::economy::audit(&guild_id, &actor, "item_definition_duplicate", &saved.id, "Duplikacja przedmiotu", &format!("źródło={id}"), now);
                    ok(json!({"ok": true, "item": saved}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["inventory", "grant"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let user = body.get("userId").and_then(Value::as_str).unwrap_or("").trim();
            let item = body.get("itemId").and_then(Value::as_str).unwrap_or("").trim();
            let qty = body.get("quantity").and_then(Value::as_i64).unwrap_or(0);
            let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
            if user.is_empty() || item.is_empty() || qty <= 0 || reason.is_empty() { return bad("Wymagane: userId, itemId, quantity > 0 i powód.".into()); }
            match crate::storage::progression::admin_grant_item(&guild_id, user, item, qty, &actor, reason, now) {
                Ok(msg) => ok(json!({"ok": true, "message": msg})), Err(err) => bad(err),
            }
        }
        (&Method::POST, ["inventory", "remove"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let user = body.get("userId").and_then(Value::as_str).unwrap_or("").trim();
            let item = body.get("itemId").and_then(Value::as_str).unwrap_or("").trim();
            let qty = body.get("quantity").and_then(Value::as_i64).unwrap_or(0);
            let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
            if user.is_empty() || item.is_empty() || qty <= 0 || reason.is_empty() { return bad("Wymagane: userId, itemId, quantity > 0 i powód.".into()); }
            match crate::storage::progression::admin_remove_item(&guild_id, user, item, qty, &actor, reason, now) {
                Ok(()) => ok(json!({"ok": true})), Err(err) => bad(err),
            }
        }
        (&Method::POST, ["inventory", "effects", "cancel"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let user = body.get("userId").and_then(Value::as_str).unwrap_or("").trim();
            let effect = body.get("effectId").and_then(Value::as_str).unwrap_or("").trim();
            let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
            match crate::storage::progression::admin_cancel_effect(&guild_id, user, effect, &actor, reason, now) {
                Ok(()) => ok(json!({"ok": true})), Err(err) => bad(err),
            }
        }
        (&Method::GET, ["users", user]) => ok(crate::storage::progression::user_progression_data(&guild_id, user)),
        (&Method::PATCH, ["effects", "settings"]) | (&Method::POST, ["effects", "settings"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let value = body.get("settings").cloned().unwrap_or_else(|| body.clone());
            let rules: crate::storage::progression::EffectSettings = match serde_json::from_value(value) {
                Ok(r) => r, Err(err) => return bad(format!("Nieprawidłowe ustawienia efektów: {err}")),
            };
            if !["extend", "replace", "max", "reject"].contains(&rules.merge_mode.as_str()) { return bad("Tryb łączenia musi być: extend, replace, max lub reject.".into()); }
            let mut rules = rules;
            rules.max_bonus = rules.max_bonus.clamp(0.0, 10.0);
            rules.max_duration_seconds = rules.max_duration_seconds.clamp(60, 31_536_000);
            let before = serde_json::to_value(crate::storage::progression::effect_settings(&guild_id)).unwrap_or(json!({}));
            match crate::storage::progression::save_effect_settings(&guild_id, &rules) {
                Ok(()) => {
                    let after = serde_json::to_value(&rules).unwrap_or(json!({}));
                    record_config_version(&guild_id, &actor, "effects", &before, &after, "Zmiana zasad łączenia efektów");
                    crate::storage::economy::audit(&guild_id, &actor, "effect_settings", "effects", "Zmiana zasad łączenia efektów", &rules.merge_mode, now);
                    ok(json!({"ok": true, "settings": rules}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::GET, ["auctions"]) => {
            let mut filter = serde_json::Map::new();
            for key in ["tab", "rarity", "search", "sort", "sourceType", "sellerId", "series"] {
                if let Some(v) = query.get(key) { filter.insert(key.to_string(), json!(v)); }
            }
            for key in ["minPrice", "maxPrice", "endingWithin"] {
                if let Some(v) = query.get(key).and_then(|v| v.parse::<i64>().ok()) { filter.insert(key.to_string(), json!(v)); }
            }
            let user = query.get("userId").map(String::as_str);
            let items: Vec<Value> = crate::storage::progression::auctions_query(&guild_id, &Value::Object(filter), user).into_iter().filter_map(|a| serde_json::to_value(a).ok()).collect();
            ok(json!({"items": items, "stats": crate::storage::progression::auction_analytics(&guild_id)}))
        }
        (&Method::GET, ["auctions", "history"]) => ok(json!({"items": crate::storage::progression::auction_history(&guild_id)})),
        (&Method::GET, ["auctions", id]) => ok(crate::storage::progression::auction_details(id)),
        (&Method::PATCH, ["auctions", "settings"]) | (&Method::POST, ["auctions", "settings"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let value = body.get("settings").cloned().unwrap_or_else(|| body.clone());
            let mut settings: crate::storage::progression::AuctionSettings = match serde_json::from_value(value) {
                Ok(s) => s, Err(err) => return bad(format!("Nieprawidłowe ustawienia aukcji: {err}")),
            };
            settings.max_active_per_user = settings.max_active_per_user.clamp(1, 50);
            settings.min_duration_minutes = settings.min_duration_minutes.clamp(1, 43_200);
            settings.max_duration_minutes = settings.max_duration_minutes.clamp(settings.min_duration_minutes, 43_200);
            settings.fee_percent = settings.fee_percent.clamp(0.0, 50.0);
            settings.min_increment_percent = settings.min_increment_percent.clamp(0.0, 100.0);
            settings.min_increment_flat = settings.min_increment_flat.clamp(0, 1_000_000_000);
            settings.listing_fee = settings.listing_fee.clamp(0, 1_000_000_000);
            settings.min_price = settings.min_price.max(1);
            settings.max_price = settings.max_price.max(settings.min_price);
            settings.anti_sniping_seconds = settings.anti_sniping_seconds.clamp(0, 3600);
            settings.anti_sniping_extend_seconds = settings.anti_sniping_extend_seconds.clamp(0, 86_400);
            settings.max_extension_seconds = settings.max_extension_seconds.clamp(0, 604_800);
            settings.history_retention_days = settings.history_retention_days.clamp(0, 3650);
            let before = serde_json::to_value(crate::storage::progression::auction_settings(&guild_id)).unwrap_or(json!({}));
            match crate::storage::progression::save_auction_settings(&guild_id, &settings) {
                Ok(()) => {
                    let after = serde_json::to_value(&settings).unwrap_or(json!({}));
                    record_config_version(&guild_id, &actor, "auctions", &before, &after, "Zmiana konfiguracji aukcji");
                    crate::storage::economy::audit(&guild_id, &actor, "auction_settings", "auctions", "Zmiana konfiguracji aukcji", "", now);
                    ok(json!({"ok": true, "settings": settings}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["auctions", id, "cancel"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
            if reason.is_empty() { return bad("Podaj powód anulowania aukcji.".into()); }
            match crate::storage::progression::cancel_auction(id, &actor, true, reason, now) {
                Ok(()) => ok(json!({"ok": true})), Err(err) => bad(err),
            }
        }
        (&Method::PATCH, ["quests", "settings"]) | (&Method::POST, ["quests", "settings"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let value = body.get("settings").cloned().unwrap_or_else(|| body.clone());
            let mut settings: crate::storage::progression::QuestSettings = match serde_json::from_value(value) {
                Ok(s) => s, Err(err) => return bad(format!("Nieprawidłowe ustawienia zadań: {err}")),
            };
            if settings.timezone.parse::<chrono_tz::Tz>().is_err() { return bad("Nieprawidłowa strefa czasowa.".into()); }
            settings.reset_hour = settings.reset_hour.clamp(0, 23);
            settings.reset_minute = settings.reset_minute.clamp(0, 59);
            settings.easy_count = settings.easy_count.clamp(0, 20);
            settings.medium_count = settings.medium_count.clamp(0, 20);
            settings.hard_count = settings.hard_count.clamp(0, 20);
            settings.claim_window_hours = settings.claim_window_hours.clamp(1, 720);
            settings.free_rerolls_per_day = settings.free_rerolls_per_day.clamp(0, 20);
            if !["individual", "same_all", "role_group", "manual"].contains(&settings.mode.as_str()) { return bad("Nieprawidłowy tryb przypisywania zadań.".into()); }
            let before = serde_json::to_value(crate::storage::progression::quest_settings(&guild_id)).unwrap_or(json!({}));
            match crate::storage::progression::save_quest_settings(&guild_id, &settings) {
                Ok(()) => {
                    let after = serde_json::to_value(&settings).unwrap_or(json!({}));
                    record_config_version(&guild_id, &actor, "quests", &before, &after, "Zmiana konfiguracji zadań");
                    crate::storage::economy::audit(&guild_id, &actor, "quest_settings", "quests", "Zmiana konfiguracji zadań", "", now);
                    ok(json!({"ok": true, "settings": settings}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::GET, ["quests", "objectives"]) => ok(crate::storage::progression::quest_objective_registry()),
        (&Method::GET, ["quests", "definitions"]) => ok(json!({"items": crate::storage::progression::quest_definitions(&guild_id)})),
        (&Method::POST, ["quests", "definitions"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let def = body.get("definition").cloned().unwrap_or_else(|| body.clone());
            match crate::storage::progression::save_quest_definition(&guild_id, &def, now) {
                Ok(()) => {
                    let id = def.get("id").and_then(Value::as_str).unwrap_or("");
                    crate::storage::economy::audit(&guild_id, &actor, "quest_definition_save", id, "Zapis definicji zadania", &format!("aktywne={}", def.get("active").and_then(Value::as_bool).unwrap_or(true)), now);
                    ok(json!({"ok": true}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["quests", "definitions", id, "duplicate"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let new_id = body.get("newId").and_then(Value::as_str).unwrap_or("").trim();
            if new_id.is_empty() { return bad("Podaj nowe ID zadania.".into()); }
            let Some(mut def) = crate::storage::progression::quest_definitions(&guild_id).into_iter().find(|d| d.get("id").and_then(Value::as_str) == Some(id)) else { return bad("Nie znaleziono zadania.".into()); };
            def["id"] = json!(new_id);
            def["name"] = json!(format!("{} (kopia)", def.get("name").and_then(Value::as_str).unwrap_or("Zadanie")));
            def["active"] = json!(false);
            match crate::storage::progression::save_quest_definition(&guild_id, &def, now) {
                Ok(()) => {
                    crate::storage::economy::audit(&guild_id, &actor, "quest_definition_duplicate", new_id, "Duplikacja zadania", &format!("źródło={id}"), now);
                    ok(json!({"ok": true}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["quests", "definitions", id, "archive"]) => {
            let Some(mut def) = crate::storage::progression::quest_definitions(&guild_id).into_iter().find(|d| d.get("id").and_then(Value::as_str) == Some(id)) else { return bad("Nie znaleziono zadania.".into()); };
            def["active"] = json!(false);
            match crate::storage::progression::save_quest_definition(&guild_id, &def, now) {
                Ok(()) => {
                    crate::storage::economy::audit(&guild_id, &actor, "quest_definition_archive", id, "Archiwizacja zadania", "", now);
                    ok(json!({"ok": true}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::GET, ["quests", "schedules"]) => ok(json!({"items": crate::storage::progression::quest_schedules(&guild_id)})),
        (&Method::POST, ["quests", "schedule"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let day = body.get("dayKey").and_then(Value::as_str).unwrap_or("").trim();
            let delete = body.get("delete").and_then(Value::as_bool).unwrap_or(false);
            if delete {
                match crate::storage::progression::delete_quest_schedule(&guild_id, day) { Ok(()) => return ok(json!({"ok": true})), Err(err) => return bad(err) }
            }
            let mode = body.get("mode").and_then(Value::as_str).unwrap_or("individual");
            let set: Vec<String> = body.get("set").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            match crate::storage::progression::save_quest_schedule(&guild_id, day, mode, &set) {
                Ok(()) => {
                    crate::storage::economy::audit(&guild_id, &actor, "quest_schedule", day, "Zmiana harmonogramu zadań", mode, now);
                    ok(json!({"ok": true}))
                }
                Err(err) => bad(err),
            }
        }
        (&Method::POST, ["quests", "simulate"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let definition_id = body.get("definitionId").and_then(Value::as_str).unwrap_or("");
            let events: Vec<(String, f64)> = body.get("events").and_then(Value::as_array).map(|a| a.iter().filter_map(|e| Some((e.get("type")?.as_str()?.to_string(), e.get("amount")?.as_f64().unwrap_or(1.0)))).collect()).unwrap_or_default();
            match crate::storage::progression::simulation_preview(&guild_id, definition_id, &events) {
                Ok(v) => ok(v), Err(err) => bad(err),
            }
        }
        (&Method::POST, ["quests", "users", user, action]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let reason = body.get("reason").and_then(Value::as_str).unwrap_or("").trim();
            match *action {
                "assign" => {
                    let def_id = body.get("definitionId").and_then(Value::as_str).unwrap_or("").trim();
                    if reason.is_empty() { return bad("Podaj powód przypisania zadania.".into()); }
                    match crate::storage::progression::admin_assign_quest(&guild_id, user, def_id, now) {
                        Ok(id) => { crate::storage::economy::audit(&guild_id, &actor, "quest_assign", &id, reason, &format!("user={user};definition={def_id}"), now); ok(json!({"ok": true, "assignmentId": id})) }
                        Err(err) => bad(err),
                    }
                }
                "progress" => {
                    let assignment_id = body.get("assignmentId").and_then(Value::as_str).unwrap_or("").trim();
                    let progress = body.get("progress").cloned().unwrap_or(json!({}));
                    if reason.is_empty() { return bad("Podaj powód zmiany postępu.".into()); }
                    match crate::storage::progression::admin_set_quest_progress(&guild_id, user, assignment_id, &progress, now) {
                        Ok(msg) => { crate::storage::economy::audit(&guild_id, &actor, "quest_progress", assignment_id, reason, &format!("user={user}"), now); ok(json!({"ok": true, "message": msg})) }
                        Err(err) => bad(err),
                    }
                }
                "complete" => {
                    let assignment_id = body.get("assignmentId").and_then(Value::as_str).unwrap_or("").trim();
                    if reason.is_empty() { return bad("Podaj powód ukończenia zadania.".into()); }
                    match crate::storage::progression::admin_complete_quest(&guild_id, user, assignment_id, now) {
                        Ok(()) => { crate::storage::economy::audit(&guild_id, &actor, "quest_complete", assignment_id, reason, &format!("user={user}"), now); ok(json!({"ok": true})) }
                        Err(err) => bad(err),
                    }
                }
                "reset" => {
                    let assignment_id = body.get("assignmentId").and_then(Value::as_str).unwrap_or("").trim();
                    if reason.is_empty() { return bad("Podaj powód resetu zadania.".into()); }
                    match crate::storage::progression::admin_reset_quest(&guild_id, user, assignment_id) {
                        Ok(()) => { crate::storage::economy::audit(&guild_id, &actor, "quest_reset", assignment_id, reason, &format!("user={user}"), now); ok(json!({"ok": true})) }
                        Err(err) => bad(err),
                    }
                }
                "reroll" => {
                    if reason.is_empty() { return bad("Podaj powód przyznania wymiany.".into()); }
                    match crate::storage::progression::admin_grant_reroll(&guild_id, user, now) {
                        Ok(()) => { crate::storage::economy::audit(&guild_id, &actor, "quest_reroll_grant", user, reason, "", now); ok(json!({"ok": true})) }
                        Err(err) => bad(err),
                    }
                }
                "cancel" => {
                    let assignment_id = body.get("assignmentId").and_then(Value::as_str).unwrap_or("").trim();
                    match crate::storage::progression::admin_cancel_assignment(&guild_id, user, assignment_id, &actor, reason, now) {
                        Ok(()) => ok(json!({"ok": true})), Err(err) => bad(err),
                    }
                }
                _ => bad("Nieznana akcja administracyjna.".into()),
            }
        }
        (&Method::GET, ["bundles"]) => ok(json!({"items": crate::storage::progression::reward_bundles(&guild_id)})),
        (&Method::POST, ["bundles"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
            let name = body.get("name").and_then(Value::as_str).unwrap_or("").trim();
            let rewards = body.get("rewards").cloned().unwrap_or(json!([]));
            match crate::storage::progression::save_reward_bundle(&guild_id, id, name, &rewards, now) {
                Ok(()) => { crate::storage::economy::audit(&guild_id, &actor, "reward_bundle_save", id, "Zapis zestawu nagród", name, now); ok(json!({"ok": true})) }
                Err(err) => bad(err),
            }
        }
        (&Method::DELETE, ["bundles", id]) => {
            match crate::storage::progression::delete_reward_bundle(&guild_id, id) {
                Ok(()) => { crate::storage::economy::audit(&guild_id, &actor, "reward_bundle_delete", id, "Usunięcie zestawu nagród", "", now); ok(json!({"ok": true})) }
                Err(err) => bad(err),
            }
        }
        (&Method::GET, ["notifications"]) => {
            let target = query.get("userId").map(String::as_str).unwrap_or(&actor);
            ok(json!({"items": crate::storage::progression::notifications_list(&guild_id, target, 100), "preferences": crate::storage::progression::notification_preferences(&guild_id, target)}))
        }
        (&Method::POST, ["notifications", "read"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let id = body.get("id").and_then(Value::as_i64).unwrap_or(0);
            let target = body.get("userId").and_then(Value::as_str).unwrap_or(&actor);
            crate::storage::progression::mark_notification_read(&guild_id, target, id, now);
            ok(json!({"ok": true}))
        }
        (&Method::PATCH, ["preferences"]) | (&Method::POST, ["preferences"]) => {
            let body = match payload() { Ok(v) => v, Err(resp) => return resp };
            let target = body.get("userId").and_then(Value::as_str).unwrap_or(&actor);
            let prefs = body.get("preferences").cloned().unwrap_or_else(|| body.clone());
            match crate::storage::progression::save_notification_preferences(&guild_id, target, &prefs, now) {
                Ok(()) => ok(json!({"ok": true, "preferences": crate::storage::progression::notification_preferences(&guild_id, target)})),
                Err(err) => bad(err),
            }
        }
        _ => method_not_allowed(Some("GET, POST, PATCH, DELETE")),
    }
}

async fn collection_api(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    let can_view = ctx.has(security::COMMANDS_MANAGE) || ctx.has(security::SYSTEM_VIEW);
    if !can_view {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let can_manage = ctx.has(security::COMMANDS_MANAGE);
    let actor = ctx.member_id();
    let now = chrono::Utc::now().timestamp();

    if rest.first() == Some(&"preview") {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let rarity = rest.get(1).copied().unwrap_or("common").to_string();
        if !matches!(rarity.as_str(), "common" | "uncommon" | "rare" | "epic" | "legendary") {
            return error(StatusCode::BAD_REQUEST, "bad_rarity", "Nieznana rzadkość.");
        }
        let settings = crate::storage::collection::get_settings(&guild_id);
        let style = settings.card_style.sanitized();
        let rarity_for_render = rarity.clone();
        let brand = crate::ui::brand_name();
        let png = crate::utils::runtime::render(move || {
            crate::ui::card::render_collection_card_styled(
                "Przykładowa Postać",
                "Sample Character",
                "Przykładowa Seria",
                &rarity_for_render,
                crate::storage::collection::rarity_stars(&rarity_for_render),
                12345,
                2500,
                12345,
                "PODGLĄD",
                None,
                None,
                None,
                None,
                &style,
                &brand,
            )
        })
        .await;
        return match png {
            Some(png) => common::bytes_response(StatusCode::OK, "image/png", png, &[]),
            None => error(StatusCode::SERVICE_UNAVAILABLE, "render_busy", "Kolejka renderowania jest pełna."),
        };
    }

    if rest == ["card-style"] {
        let settings = crate::storage::collection::get_settings(&guild_id);
        match *method {
            Method::GET => {
                return ok(json!({
                    "style": settings.card_style.sanitized(),
                    "defaults": crate::storage::collection::CardStyle::default(),
                    "rarities": ["common", "uncommon", "rare", "epic", "legendary"],
                }));
            }
            Method::PATCH | Method::POST | Method::PUT => {
                if !can_manage {
                    return forbidden();
                }
                let payload = match parse_body_object(body) {
                    Ok(value) => value,
                    Err(response) => return response,
                };
                let value = payload
                    .get("style")
                    .or_else(|| payload.get("cardStyle"))
                    .cloned()
                    .unwrap_or(payload);
                let mut style: crate::storage::collection::CardStyle = match serde_json::from_value(value) {
                    Ok(style) => style,
                    Err(err) => {
                        return error(
                            StatusCode::BAD_REQUEST,
                            "bad_card_style",
                            &format!("Nieprawidłowy styl karty: {err}"),
                        );
                    }
                };
                let issues = style.validate();
                if !issues.is_empty() {
                    return error(StatusCode::BAD_REQUEST, "bad_card_style", &issues.join(" "));
                }
                style = style.sanitized();
                let before = serde_json::to_value(&settings).unwrap_or(json!({}));
                let mut updated = settings.clone();
                updated.card_style = style.clone();
                if let Err(err) = crate::storage::collection::save_settings(&guild_id, &updated) {
                    return error(StatusCode::INTERNAL_SERVER_ERROR, "save_failed", &err);
                }
                let after = serde_json::to_value(&updated).unwrap_or(json!({}));
                record_config_version(&guild_id, &actor, "collection", &before, &after, "Zmiana Character Card Editor");
                collection_audit(&guild_id, &actor, "card_style_update", "collection_card_style", "Zmiana wyglądu karty postaci w Character Card Editor", "collection_card_style", now);
                return ok(json!({ "ok": true, "style": style }));
            }
            _ => return method_not_allowed(Some("GET, PATCH")),
        }
    }

    if rest == ["card-style", "preview"] {
        if *method != Method::POST && *method != Method::GET {
            return method_not_allowed(Some("GET, POST"));
        }
        let settings = crate::storage::collection::get_settings(&guild_id);
        let payload = if *method == Method::POST {
            match parse_body_object(body) {
                Ok(value) => value,
                Err(response) => return response,
            }
        } else {
            json!({})
        };
        let style = if let Some(value) = payload
            .get("style")
            .or_else(|| payload.get("cardStyle"))
            .cloned()
        {
            match serde_json::from_value::<crate::storage::collection::CardStyle>(value) {
                Ok(style) => {
                    let issues = style.validate();
                    if !issues.is_empty() {
                        return error(StatusCode::BAD_REQUEST, "bad_card_style", &issues.join(" "));
                    }
                    style.sanitized()
                }
                Err(err) => {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "bad_card_style",
                        &format!("Nieprawidłowy styl karty: {err}"),
                    );
                }
            }
        } else {
            settings.card_style.sanitized()
        };
        let rarity = payload
            .get("rarity")
            .and_then(Value::as_str)
            .unwrap_or("epic")
            .to_string();
        if !matches!(rarity.as_str(), "common" | "uncommon" | "rare" | "epic" | "legendary") {
            return error(StatusCode::BAD_REQUEST, "bad_rarity", "Nieznana rzadkość.");
        }
        let character = payload
            .get("characterId")
            .and_then(Value::as_i64)
            .and_then(crate::storage::collection::get_character)
            .or_else(|| crate::storage::collection::search_characters("", 1).into_iter().next())
            .unwrap_or_else(|| crate::storage::collection::CharacterRow {
                character_id: 12345,
                name: "Przykładowa Postać".into(),
                native_name: "サンプル".into(),
                image: String::new(),
                site_url: "https://anilist.co/character/12345".into(),
                description: String::new(),
                favourites: 12345,
                gender: "Female".into(),
                has_anime: true,
                has_manga: false,
                series: "Przykładowa Seria".into(),
                series_json: vec!["Przykładowa Seria".into()],
                rarity: rarity.clone(),
                value: 2500,
                updated_at: now,
                blocked: false,
            });
        let status = payload
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("DOSTĘPNA")
            .to_string();
        let owner_name = payload
            .get("ownerName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.chars().take(60).collect::<String>());
        let image = if character.image.is_empty() {
            None
        } else {
            crate::utils::images::load(&character.image).await
        };
        let owner_avatar_url = payload
            .get("ownerAvatarUrl")
            .and_then(Value::as_str)
            .map(str::to_string);
        let owner_avatar = match owner_avatar_url.as_deref() {
            Some(url) if url.starts_with("https://") => crate::utils::images::load_avatar(url).await,
            _ => None,
        };
        let name = character.name.clone();
        let native = character.native_name.clone();
        let series = character.series.clone();
        let rarity_use = character.rarity.clone();
        let stars = crate::storage::collection::rarity_stars(&rarity_use);
        let favourites = character.favourites.max(0) as u64;
        let value = character.value;
        let character_id = character.character_id.max(0) as u64;
        let brand = crate::ui::brand_name();
        let png = crate::utils::runtime::render(move || {
            crate::ui::card::render_collection_card_styled(
                &name,
                &native,
                &series,
                &rarity_use,
                stars,
                favourites,
                value,
                character_id,
                &status,
                owner_name.as_deref(),
                owner_avatar.as_deref(),
                image.as_ref(),
                None,
                &style,
                &brand,
            )
        })
        .await;
        return match png {
            Some(png) => common::bytes_response(StatusCode::OK, "image/png", png, &[]),
            None => error(StatusCode::SERVICE_UNAVAILABLE, "render_busy", "Kolejka renderowania jest pełna."),
        };
    }

    if rest == ["diagnostics"] {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let data = crate::storage::collection::dashboard_data(&guild_id);
        return ok(data.get("diagnostics").cloned().unwrap_or_else(|| crate::storage::collection::diagnostics(&guild_id)));
    }

    if rest == ["pool"] {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let mut payload = crate::storage::collection::pool_inspector(&guild_id);
        if let Some(object) = payload.as_object_mut() {
            object.insert(
                "cardPngCache".into(),
                crate::commands::postac::card_cache_stats(),
            );
            object.insert(
                "timings".into(),
                json!(crate::storage::collection::recent_roll_timings(
                    Some(&guild_id),
                    30
                )),
            );
        }
        return ok(payload);
    }

    if rest == ["pool", "sync"] {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        if !can_manage {
            return forbidden();
        }
        let settings = crate::storage::collection::get_settings(&guild_id);
        let started = std::time::Instant::now();
        return match crate::systems::anime_pool::sync_pool_now(&settings).await {
            Ok(synced) => {
                collection_audit(
                    &guild_id,
                    &actor,
                    "pool_sync",
                    "anime_pool",
                    "Ręczna synchronizacja puli postaci z AniList",
                    &format!(
                        "synced={synced}; target={}; duration_ms={}",
                        settings.pool_target_size,
                        started.elapsed().as_millis()
                    ),
                    now,
                );
                let mut pool = crate::storage::collection::pool_inspector(&guild_id);
                if let Some(object) = pool.as_object_mut() {
                    object.insert(
                        "cardPngCache".into(),
                        crate::commands::postac::card_cache_stats(),
                    );
                }
                ok(json!({
                    "ok": true,
                    "synced": synced,
                    "durationMs": started.elapsed().as_millis() as u64,
                    "pool": pool,
                }))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "pool_sync_failed", &err),
        };
    }

    if rest == ["cache", "clear"] {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        if !can_manage {
            return forbidden();
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let scope = payload
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("cards");
        if !matches!(scope, "cards" | "anilist" | "all") {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_scope",
                "scope musi być cards, anilist lub all.",
            );
        }
        let cleared_cards = if matches!(scope, "cards" | "all") {
            crate::commands::postac::clear_card_cache()
        } else {
            0
        };
        let cleared_anilist = if matches!(scope, "anilist" | "all") {
            let before = crate::utils::anilist::status()
                .get("cacheSize")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            crate::utils::anilist::clear();
            before
        } else {
            0
        };
        collection_audit(
            &guild_id,
            &actor,
            "cache_clear",
            "anime_collection_cache",
            "Bezpieczne odświeżenie cache Anime Collection",
            &format!("scope={scope}; cards={cleared_cards}; anilist={cleared_anilist}"),
            now,
        );
        return ok(json!({
            "ok": true,
            "scope": scope,
            "clearedCards": cleared_cards,
            "clearedAniList": cleared_anilist,
            "cache": {
                "cardPng": crate::commands::postac::card_cache_stats(),
                "anilist": crate::utils::anilist::status(),
                "images": crate::utils::images::status(),
            },
        }));
    }

    if rest == ["simulate"] {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let requested = payload
            .get("count")
            .or_else(|| payload.get("rolls"))
            .and_then(Value::as_i64)
            .unwrap_or(1000);
        let count = requested.clamp(1, 100_000) as usize;
        let user_id = payload
            .get("userId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let filter_type = payload
            .get("filterType")
            .and_then(Value::as_str)
            .unwrap_or("all")
            .to_string();
        if !matches!(
            filter_type.as_str(),
            "all" | "waifu" | "husbando" | "anime" | "manga"
        ) {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_filter",
                "filterType musi być all, waifu, husbando, anime lub manga.",
            );
        }
        let seed = payload
            .get("seed")
            .and_then(Value::as_u64)
            .or_else(|| payload.get("seed").and_then(Value::as_i64).map(|v| v as u64));
        let gid = guild_id.clone();
        let result = tokio::task::spawn_blocking(move || {
            crate::storage::collection::simulate_rolls(
                &gid,
                user_id.as_deref(),
                &filter_type,
                count,
                seed,
            )
        })
        .await;
        return match result {
            Ok(Ok(value)) => ok(value),
            Ok(Err(err)) => error(StatusCode::BAD_REQUEST, "simulation_failed", &err),
            Err(err) => error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "simulation_failed",
                &err.to_string(),
            ),
        };
    }

    if rest.first() == Some(&"admin") {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        if !can_manage {
            return forbidden();
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let reason = payload
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Operacja administracyjna Anime Collection")
            .chars()
            .take(200)
            .collect::<String>();
        match rest {
            ["admin", "rolls", roll_id, "cancel"] => {
                let cancelled = crate::storage::collection::admin_cancel_roll(&guild_id, roll_id, now);
                if !cancelled {
                    return error(StatusCode::NOT_FOUND, "roll_not_active", "Losowanie nie istnieje lub nie jest aktywne.");
                }
                collection_audit(&guild_id, &actor, "admin_cancel_roll", roll_id, &reason, &format!("roll_id={roll_id}"), now);
                return ok(json!({ "ok": true, "cancelled": true, "rollId": roll_id }));
            }
            ["admin", "users", user_id, "reset-cooldown"] => {
                let changed = crate::storage::collection::admin_reset_cooldown(&guild_id, user_id);
                collection_audit(&guild_id, &actor, "admin_reset_cooldown", user_id, &reason, &format!("changed={changed}"), now);
                return ok(json!({ "ok": true, "changed": changed, "userId": user_id }));
            }
            ["admin", "users", user_id, "reset-limits"] => {
                let changed = crate::storage::collection::admin_reset_limits(&guild_id, user_id, now);
                collection_audit(&guild_id, &actor, "admin_reset_limits", user_id, &reason, &format!("changed={changed}"), now);
                return ok(json!({ "ok": true, "changed": changed, "userId": user_id }));
            }
            _ => {
                return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono operacji administracyjnej.");
            }
        }
    }

    if !rest.is_empty() {
        return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono endpointu.");
    }
    match *method {
        Method::GET => ok(crate::storage::collection::dashboard_data(&guild_id)),
        Method::PATCH | Method::POST => {
            if !can_manage {
                return forbidden();
            }
            let payload = match parse_body_object(body) {
                Ok(value) => value,
                Err(response) => return response,
            };
            let existing = crate::storage::collection::get_settings(&guild_id);
            let incoming = payload.get("settings").cloned().unwrap_or(payload);
            let settings = match crate::storage::collection::merge_settings(&existing, &incoming) {
                Ok(settings) => settings,
                Err(err) => {
                    return error(StatusCode::BAD_REQUEST, "bad_settings", &err);
                }
            };
            let before = serde_json::to_value(crate::storage::collection::get_settings(&guild_id)).unwrap_or(json!({}));
            if let Err(err) = crate::storage::collection::save_settings(&guild_id, &settings) {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "save_failed", &err);
            }
            let after = serde_json::to_value(&settings).unwrap_or(json!({}));
            record_config_version(&guild_id, &actor, "collection", &before, &after, "Zmiana konfiguracji Anime Collection");
            collection_audit(&guild_id, &actor, "settings_update", "collection_settings", "Zmiana konfiguracji przez dashboard", "collection_settings", now);
            ok(json!({ "ok": true, "settings": settings }))
        }
        _ => method_not_allowed(Some("GET, PATCH")),
    }
}

fn collection_audit(guild_id: &str, actor: &str, action: &str, target: &str, reason: &str, detail: &str, now: i64) {
    crate::storage::collection::audit_record_db(guild_id, actor, action, target, reason, detail, now);
    let action_name = format!("collection.{action}");
    stores::audit_record(
        guild_id,
        actor,
        &action_name,
        "collection",
        Some(target),
        None,
        Some(detail),
        Some("success"),
        Some(reason),
    );
}

async fn commands_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let can_view = ctx.has(security::COMMANDS_MANAGE) || ctx.has(security::SYSTEM_VIEW);
    if !can_view {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let actor = ctx.member_id();
    let action = rest.first().copied().unwrap_or("");
    let command_name = rest.get(1).copied().unwrap_or("");
    if *method == Method::POST && action == "sync" {
        if !ctx.has(security::COMMANDS_MANAGE) {
            return forbidden();
        }
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "runtime_unavailable",
                "Bot nie jest połączony z Discordem — synchronizacja rejestru komend jest chwilowo niedostępna.",
            );
        };
        let synced = crate::events::custom_commands::sync_guild_id_string(runtime, &guild_id).await;
        stores::audit_record(
            &guild_id,
            &actor,
            "commands.sync",
            "commands",
            Some(&guild_id),
            None,
            Some(&format!("custom={synced}")),
            Some("success"),
            Some("Synchronizacja rejestru komend z Discordem"),
        );
        return ok(json!({
            "ok": true,
            "synced": synced,
            "totalBuiltIn": crate::command_manager().count(),
            "guildId": guild_id,
            "scope": "guild",
        }));
    }
    if !command_name.is_empty() && (*method == Method::PATCH || *method == Method::PUT) {
        if !ctx.has(security::COMMANDS_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(response) => return response,
        };
        let before = crate::storage::command_config::effective_command(&guild_id, command_name);
        match crate::storage::command_config::set_override(&guild_id, command_name, &payload, &actor) {
            Ok(after) => {
                stores::audit_record(
                    &guild_id,
                    &actor,
                    "command.update",
                    "commands",
                    Some(command_name),
                    Some(&before.to_string()),
                    Some(&after.to_string()),
                    Some("success"),
                    Some("Zmiana konfiguracji komendy z dashboardu"),
                );
                return ok(json!({ "ok": true, "command": after }));
            }
            Err(message) => {
                return error(StatusCode::BAD_REQUEST, "bad_command_config", &message);
            }
        }
    }
    if *method == Method::POST && !command_name.is_empty() && rest.get(2) == Some(&"reset") {
        if !ctx.has(security::COMMANDS_MANAGE) {
            return forbidden();
        }
        let before = crate::storage::command_config::effective_command(&guild_id, command_name);
        if crate::storage::command_config::reset_override(&guild_id, command_name) {
            let after = crate::storage::command_config::effective_command(&guild_id, command_name);
            stores::audit_record(
                &guild_id,
                &actor,
                "command.reset",
                "commands",
                Some(command_name),
                Some(&before.to_string()),
                Some(&after.to_string()),
                Some("success"),
                Some("Przywrócenie domyślnej konfiguracji komendy"),
            );
            return ok(json!({ "ok": true, "command": after }));
        }
        return ok(json!({
            "ok": true,
            "command": crate::storage::command_config::effective_command(&guild_id, command_name),
            "changed": false,
        }));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, PATCH, POST"));
    }
    let catalog = crate::commands::registry::help_catalog(&crate::command_manager().definitions());
    let stats = crate::commands::registry::stats_snapshot();
    let effective: std::collections::HashMap<String, Value> =
        crate::storage::command_config::effective_commands(&guild_id)
            .into_iter()
            .filter_map(|item| {
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                name.map(|name| (name, item))
            })
            .collect();
    let search = q(query, "q", "").trim().to_lowercase();
    let category = q(query, "category", "").trim().to_lowercase();
    let module_filter = q(query, "module", "").trim().to_lowercase();
    let enabled_filter = q(query, "enabled", "").trim().to_lowercase();
    let items: Vec<Value> = catalog
        .into_iter()
        .filter_map(|entry| {
            if !command_name.is_empty() && entry.name != command_name {
                return None;
            }
            if !category.is_empty() && entry.category.id() != category {
                return None;
            }
            if !module_filter.is_empty() && entry.module.to_lowercase() != module_filter {
                return None;
            }
            let policy = effective.get(&entry.name).cloned().unwrap_or_else(|| {
                crate::storage::command_config::effective_command(&guild_id, &entry.name)
            });
            let enabled = policy.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            if enabled_filter == "true" && !enabled {
                return None;
            }
            if enabled_filter == "false" && enabled {
                return None;
            }
            if !search.is_empty() {
                let haystack = format!(
                    "{} {} {} {}",
                    entry.name,
                    entry.description,
                    entry.category.label(),
                    entry.module
                )
                .to_lowercase();
                if !haystack.contains(&search) {
                    return None;
                }
            }
            let stat = stats.get(&entry.name).cloned().unwrap_or_default();
            let average_ms = if stat.uses > 0 {
                ((stat.total_ms as f64 / stat.uses as f64) * 10.0).round() / 10.0
            } else {
                0.0
            };
            let mut item = json!({
                "name": entry.name,
                "description": entry.description,
                "category": entry.category.id(),
                "categoryLabel": entry.category.label(),
                "module": entry.module,
                "permissions": entry.permissions,
                "admin": entry.admin,
                "example": entry.example,
                "usages": entry.usages,
                "usageCount": stat.uses,
                "deniedCount": stat.denied,
                "lastUsed": if stat.last_used > 0 { Value::from(stat.last_used) } else { Value::Null },
                "averageMs": average_ms,
                "errorCount": stat.errors,
            });
            if let (Some(target), Some(source)) = (item.as_object_mut(), policy.as_object()) {
                for key in [
                    "enabled",
                    "cooldownSeconds",
                    "defaultCooldownSeconds",
                    "requiredRoles",
                    "allowedChannels",
                    "overridden",
                    "updatedAt",
                    "updatedBy",
                    "requiresDiscordSync",
                    "requiresRestart",
                ] {
                    if let Some(value) = source.get(key) {
                        target.insert(key.to_string(), value.clone());
                    }
                }
            }
            Some(item)
        })
        .collect();
    if !command_name.is_empty() && *method == Method::GET {
        return match items.into_iter().next() {
            Some(item) => ok(item),
            None => error(StatusCode::NOT_FOUND, "command_not_found", "Nie znaleziono komendy."),
        };
    }
    let categories: Vec<Value> = crate::commands::registry::Category::ALL
        .iter()
        .map(|category| {
            json!({
                "id": category.id(),
                "label": category.label(),
                "description": category.description(),
            })
        })
        .collect();
    let total = items.len();
    let disabled = items
        .iter()
        .filter(|item| item.get("enabled").and_then(Value::as_bool) == Some(false))
        .count();
    ok(json!({
        "items": items,
        "total": total,
        "disabledCount": disabled,
        "categories": categories,
        "configuredGuildId": guild_id,
        "registrationScope": "guild",
        "runtimeEnforced": true,
    }))
}

fn analytics(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    if !ctx.has(security::ANALYTICS_VIEW) {
        return forbidden();
    }
    let month = query.get("month").and_then(|value| value.parse::<i32>().ok());
    let year = query.get("year").and_then(|value| value.parse::<i32>().ok());
    let raw_period = query.get("period").map(String::as_str);
    let custom_period = if raw_period == Some("custom") {
        let from = query.get("from").map(String::as_str).unwrap_or("");
        let to = query.get("to").map(String::as_str).unwrap_or("");
        if !from.is_empty() && !to.is_empty() { Some(format!("custom:{from}:{to}")) } else { None }
    } else {
        None
    };
    let period = web_analytics::period_key(custom_period.as_deref().or(raw_period), month, year);
    let snapshot = web_analytics::snapshot(
        &ctx.guild_id(),
        &period,
        month,
        year,
        None,
        Some(&ctx.guild),
    );
    ok(snapshot)
}

fn matches_term(value: &str, term: &str) -> bool {
    value.to_lowercase().contains(term)
}

fn search(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    let can_users = ctx.has(security::USERS_VIEW);
    let can_dashboard = ctx.has(security::DASHBOARD_VIEW);
    let can_audit = ctx.has(security::AUDIT_VIEW);
    let can_tickets = ctx.has(security::TICKETS_VIEW);
    let can_questions = ctx.has(security::CONFIG_VIEW);
    if !can_users && !can_dashboard && !can_audit && !can_tickets {
        return forbidden();
    }
    let guild = &ctx.guild;
    let guild_id = ctx.guild_id();
    let mut raw = q(query, "q", "").trim().to_string();
    if raw.chars().count() > 64 {
        raw = raw.chars().take(64).collect();
    }
    let term = raw.to_lowercase();
    let mut users = Vec::new();
    if can_users && raw.chars().count() >= 2 {
        let mut matches: Vec<&serenity::all::Member> = guild
            .members
            .iter()
            .filter(|member| {
                if member.user.bot() {
                    return false;
                }
                let name = member.display_name().to_lowercase();
                name.contains(&term) || member.user.id.get().to_string().contains(&raw)
            })
            .take(200)
            .collect();
        matches.sort_by(|a, b| {
            a.display_name()
                .to_lowercase()
                .cmp(&b.display_name().to_lowercase())
        });
        for member in matches.into_iter().take(8) {
            let mut item = json!({
                "id": member.user.id.get().to_string(),
                "name": member.display_name(),
                "avatar": member
                    .avatar_url()
                    .unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
            });
            if let Some(role) = member
                .roles
                .iter()
                .filter_map(|role_id| guild.roles.get(role_id))
                .max_by_key(|role| role.position)
                && let Some(obj) = item.as_object_mut()
            {
                obj.insert("role".into(), json!(role.name.to_string()));
            }
            users.push(item);
        }
    }
    let mut events = Vec::new();
    if can_users && raw.chars().count() >= 2 {
        for event in state()
            .member_events
            .events(&guild_id, "all", &raw)
            .into_iter()
            .take(6)
        {
            events.push(json!({
                "id": event.id,
                "userId": event.user_id,
                "name": event.name,
                "avatar": event.avatar,
                "type": event.kind,
                "at": event.at,
            }));
        }
    }
    let mut tickets = Vec::new();
    if can_tickets && raw.chars().count() >= 2
        && let Ok(category_id) = crate::config_snapshot().ticket_category.trim().parse::<u64>() {
            let category_id = serenity::all::ChannelId::new(category_id);
            for channel in guild.viewable_channels.iter() {
                if tickets.len() >= 5 {
                    break;
                }
                if channel.parent_id != Some(category_id) {
                    continue;
                }
                let name = channel.base.name.to_lowercase();
                if name.contains(&term) || channel.id.get().to_string().contains(&raw) {
                    tickets.push(json!({
                        "id": channel.id.get().to_string(),
                        "name": channel.base.name.to_string(),
                    }));
                }
            }
        }
    let mut audit_items = Vec::new();
    if can_audit && raw.chars().count() >= 2 {
        for entry in stores::audit_list(Some(&guild_id), 50, 0) {
            if audit_items.len() >= 5 {
                break;
            }
            let fields = [
                str_of(&entry, "action", ""),
                str_of(&entry, "module", ""),
                str_of(&entry, "target", ""),
                str_of(&entry, "actorId", ""),
                str_of(&entry, "reason", ""),
            ];
            if !fields.iter().any(|value| matches_term(value, &term)) {
                continue;
            }
            let actor_id = str_of(&entry, "actorId", "");
            let mut item = json!({
                "id": str_of(&entry, "id", ""),
                "action": str_of(&entry, "action", ""),
                "module": str_of(&entry, "module", ""),
                "target": str_of(&entry, "target", ""),
                "actorId": actor_id,
                "result": str_of(&entry, "result", ""),
                "timestamp": i64_of(&entry, "timestamp", 0),
            });
            if let Ok(actor_id) = actor_id.parse::<u64>()
                && let Some(actor) = guild.members.get(&serenity::all::UserId::new(actor_id))
                && let Some(obj) = item.as_object_mut()
            {
                obj.insert("actorName".into(), json!(actor.display_name()));
            }
            audit_items.push(item);
        }
    }
    let mut giveaways = Vec::new();
    if can_dashboard && raw.chars().count() >= 2 {
        state().giveaways.read(|map| {
            for (id, gift) in map {
                if giveaways.len() >= 5 {
                    break;
                }
                if !matches_term(&gift.prize, &term) {
                    continue;
                }
                giveaways.push(json!({
                    "id": id,
                    "prize": gift.prize,
                    "participants": gift.participants.len(),
                    "endUnix": gift.end_unix,
                }));
            }
        });
    }
    let mut polls = Vec::new();
    if can_dashboard && raw.chars().count() >= 2 {
        state().polls.read(|map| {
            for (id, poll) in map {
                if polls.len() >= 5 {
                    break;
                }
                if !matches_term(&poll.question, &term) {
                    continue;
                }
                polls.push(json!({
                    "id": id,
                    "question": poll.question,
                    "author": poll.author,
                }));
            }
        });
    }
    let mut suggestions = Vec::new();
    if can_dashboard && raw.chars().count() >= 2 {
        state().suggestions.read(|map| {
            for (id, suggestion) in map {
                if suggestions.len() >= 5 {
                    break;
                }
                if !matches_term(&suggestion.content, &term) {
                    continue;
                }
                suggestions.push(json!({
                    "id": id,
                    "content": truncate_chars(&suggestion.content, 180),
                    "author": suggestion.author,
                    "status": suggestion.status,
                }));
            }
        });
    }
    let mut questions = Vec::new();
    if can_questions && raw.chars().count() >= 2 {
        state().questions.read(|data| {
            for question in &data.questions {
                if questions.len() >= 6 {
                    break;
                }
                if !matches_term(&question.text, &term)
                    && !matches_term(&question.category, &term)
                {
                    continue;
                }
                questions.push(json!({
                    "id": question.id,
                    "text": question.text,
                    "category": question.category,
                    "active": question.active,
                }));
            }
        });
    }
    let can_economy = ctx.has(security::COMMANDS_MANAGE) || ctx.has(security::SYSTEM_VIEW);
    let can_moderation = ctx.has(security::MODERATION_VIEW);
    let mut channels = Vec::new();
    let mut roles = Vec::new();
    if raw.chars().count() >= 1 && (can_dashboard || can_users) {
        for channel in guild.viewable_channels.iter().take(400) {
            if channels.len() >= 8 { break; }
            let name = channel.base.name.to_lowercase();
            if name.contains(&term) || channel.id.get().to_string().contains(&raw) {
                channels.push(json!({
                    "id": channel.id.get().to_string(),
                    "name": channel.base.name.to_string(),
                    "kind": format!("{:?}", channel.base.kind),
                    "categoryId": channel.parent_id.map(|id| id.get().to_string()),
                }));
            }
        }
        for role in guild.roles.iter().take(400) {
            if roles.len() >= 8 { break; }
            if role.id.get() == guild.id.get() { continue; }
            let name = role.name.to_lowercase();
            if name.contains(&term) || role.id.get().to_string().contains(&raw) {
                roles.push(json!({
                    "id": role.id.get().to_string(),
                    "name": role.name.to_string(),
                    "color": format!("#{:06X}", role.colour.0 & 0xFFFFFF),
                    "position": role.position,
                }));
            }
        }
    }
    let mut commands = Vec::new();
    if raw.chars().count() >= 2 && can_dashboard {
        let is_admin = guild.member_permissions(&ctx.member).contains(serenity::all::Permissions::ADMINISTRATOR) || ctx.member.user.id == guild.owner_id;
        for meta in crate::commands::registry::COMMANDS.iter() {
            if commands.len() >= 8 { break; }
            if meta.admin && !is_admin { continue; }
            if meta.name.to_lowercase().contains(&term) || meta.description.to_lowercase().contains(&term) {
                commands.push(json!({
                    "id": meta.name,
                    "name": format!("/{}", meta.name),
                    "description": meta.description,
                    "category": meta.category.label(),
                    "module": meta.module,
                    "admin": meta.admin,
                }));
            }
        }
    }
    let mut anime = Vec::new();
    if raw.chars().count() >= 2 && can_dashboard {
        for ch in crate::storage::collection::search_characters(&raw, 6) {
            anime.push(json!({
                "id": ch.character_id,
                "name": ch.name,
                "series": ch.series,
                "rarity": ch.rarity,
                "image": ch.image,
            }));
        }
    }
    let mut items = Vec::new();
    let mut auctions = Vec::new();
    let mut quests = Vec::new();
    let mut transactions = Vec::new();
    if raw.chars().count() >= 2 && can_economy {
        for def in crate::storage::progression::definitions(&guild_id, &raw).into_iter().take(6) {
            items.push(json!({
                "id": def.id,
                "name": def.name,
                "rarity": def.rarity,
                "type": def.item_type,
                "emoji": def.emoji,
                "price": def.base_price,
            }));
        }
        let filter = json!({ "tab": "all", "search": raw, "sort": "newest" });
        for auction in crate::storage::progression::auctions_query(&guild_id, &filter, None).into_iter().take(6) {
            auctions.push(json!({
                "id": auction.id,
                "name": auction.item_name,
                "rarity": auction.rarity,
                "price": auction.current_price,
                "status": auction.status,
                "sellerId": auction.seller_id,
                "endsAt": auction.ends_at,
            }));
        }
        for quest in crate::storage::progression::quest_definitions(&guild_id).into_iter().take(80) {
            if quests.len() >= 6 { break; }
            let name = quest.get("name").and_then(Value::as_str).unwrap_or("");
            let id = quest.get("id").and_then(Value::as_str).unwrap_or("");
            if name.to_lowercase().contains(&term) || id.to_lowercase().contains(&term) {
                quests.push(json!({
                    "id": id,
                    "name": name,
                    "difficulty": quest.get("difficulty").cloned().unwrap_or(json!("easy")),
                    "icon": quest.get("icon").cloned().unwrap_or(json!("📜")),
                    "active": quest.get("active").cloned().unwrap_or(json!(true)),
                }));
            }
        }
        if let Some(conn) = crate::storage::collection::shared_connection() {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            let like = format!("%{}%", raw);
            if let Ok(mut stmt) = guard.prepare("SELECT id,user_id,amount,kind,reason,created_at FROM economy_transactions WHERE guild_id=?1 AND (reason LIKE ?2 OR kind LIKE ?2 OR id LIKE ?2 OR idempotency_key LIKE ?2) ORDER BY created_at DESC LIMIT 6") {
                if let Ok(rows) = stmt.query_map(rusqlite::params![guild_id, like], |row| Ok(json!({
                    "id": row.get::<_, String>(0)?,
                    "userId": row.get::<_, String>(1)?,
                    "amount": row.get::<_, i64>(2)?,
                    "kind": row.get::<_, String>(3)?,
                    "reason": row.get::<_, String>(4)?,
                    "createdAt": row.get::<_, i64>(5)?,
                }))) {
                    transactions.extend(rows.flatten());
                }
            }
        }
    }
    let mut moderation_cases = Vec::new();
    if raw.chars().count() >= 2 && can_moderation {
        let mut found = Vec::new();
        state().warnings.read(|map| {
            for (user_id, entries) in map.iter().take(500) {
                for (index, item) in entries.iter().enumerate().take(50) {
                    if found.len() >= 8 { break; }
                    if user_id.contains(&raw) || matches_term(&item.reason, &term) || matches_term(&item.moderator, &term) {
                        found.push(json!({
                            "id": format!("{user_id}:{index}"),
                            "userId": user_id,
                            "moderator": item.moderator,
                            "reason": item.reason,
                            "at": item.at,
                        }));
                    }
                }
            }
        });
        moderation_cases = found;
    }
    let mut automations = Vec::new();
    if raw.chars().count() >= 2 && (can_questions || can_dashboard) {
        for cmd in state().custom_commands.read(|data| data.commands.clone()) {
            if automations.len() >= 6 { break; }
            if !cmd.guild_id.is_empty() && cmd.guild_id != guild_id { continue; }
            if matches_term(&cmd.name, &term) || matches_term(&cmd.description, &term) {
                automations.push(json!({ "id": cmd.id, "name": format!("/{}", cmd.name), "kind": "custom_command", "description": cmd.description, "enabled": cmd.enabled }));
            }
        }
        for workflow in state().workflows.read(|data| data.workflows.clone()) {
            if automations.len() >= 10 { break; }
            let workflow_guild = workflow.get("guildId").and_then(Value::as_str).unwrap_or("");
            if !workflow_guild.is_empty() && workflow_guild != guild_id { continue; }
            let name = workflow.get("name").and_then(Value::as_str).unwrap_or("");
            if matches_term(name, &term) {
                automations.push(json!({
                    "id": workflow.get("id").and_then(Value::as_str).unwrap_or(""),
                    "name": name,
                    "kind": "workflow",
                    "description": workflow.get("trigger").and_then(Value::as_str).unwrap_or(""),
                    "enabled": workflow.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                }));
            }
        }
    }
    ok(json!({
        "query": raw,
        "memberCacheComplete": guild.members.len() >= guild.member_count.get() as usize,
        "users": users,
        "events": events,
        "tickets": tickets,
        "audit": audit_items,
        "giveaways": giveaways,
        "polls": polls,
        "suggestions": suggestions,
        "questions": questions,
        "channels": channels,
        "roles": roles,
        "commands": commands,
        "anime": anime,
        "items": items,
        "auctions": auctions,
        "quests": quests,
        "transactions": transactions,
        "moderation": moderation_cases,
        "automations": automations,
    }))
}

fn member_events(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    if !ctx.has(security::USERS_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let kind = q(query, "type", "all");
    let search = q(query, "query", "");
    let page = q_int(query, "page", 1).max(1) as usize;
    let limit = clamp_i64(q_int(query, "limit", 50), 1, 100) as usize;
    let filtered = state().member_events.events(&guild_id, kind, search);
    let total = filtered.len();
    let from = ((page - 1) * limit).min(total);
    let to = (from + limit).min(total);
    let items: Vec<Value> = filtered[from..to]
        .iter()
        .map(|event| {
            let present = event
                .user_id
                .parse::<u64>()
                .ok()
                .and_then(|id| ctx.guild.members.get(&serenity::all::UserId::new(id)))
                .is_some();
            json!({
                "id": event.id,
                "userId": event.user_id,
                "name": event.name,
                "avatar": event.avatar,
                "type": event.kind,
                "at": event.at,
                "accountCreatedAt": event.account_created_at,
                "joinedAt": event.joined_at,
                "present": present,
                "tenureSeconds": if event.kind == "leave" && event.joined_at > 0 {
                    (event.at - event.joined_at).max(0)
                } else {
                    0
                },
            })
        })
        .collect();
    let summary = serde_json::to_value(state().member_events.summary(&guild_id)).unwrap_or(json!({}));
    let insights = Value::Object(
        state()
            .member_events
            .insights(&guild_id)
            .into_iter()
            .collect(),
    );
    ok(json!({
        "guildId": guild_id,
        "page": page,
        "limit": limit,
        "total": total,
        "trackingStart": state().member_events.tracking_start(),
        "summary": summary,
        "insights": insights,
        "items": items,
    }))
}

fn member_events_export(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    if !ctx.has(security::USERS_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let filtered = state()
        .member_events
        .events(&guild_id, q(query, "type", "all"), q(query, "query", ""));
    let mut csv = String::from("\u{FEFF}");
    csv.push_str("event_id,type,user_id,name,event_at,account_created_at,joined_at,tenure_seconds,present\n");
    for event in filtered {
        let present = event
            .user_id
            .parse::<u64>()
            .ok()
            .and_then(|id| ctx.guild.members.get(&serenity::all::UserId::new(id)))
            .is_some();
        let at = chrono::DateTime::<chrono::Utc>::from_timestamp(event.at, 0)
            .map(|d| d.to_rfc3339())
            .unwrap_or_default();
        let account = if event.account_created_at > 0 {
            chrono::DateTime::<chrono::Utc>::from_timestamp(event.account_created_at, 0)
                .map(|d| d.to_rfc3339())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let joined = if event.joined_at > 0 {
            chrono::DateTime::<chrono::Utc>::from_timestamp(event.joined_at, 0)
                .map(|d| d.to_rfc3339())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let tenure = if event.kind == "leave" && event.joined_at > 0 {
            (event.at - event.joined_at).max(0)
        } else {
            0
        };
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            event.id,
            csv_field(&event.kind),
            csv_field(&event.user_id),
            csv_field(&event.name),
            csv_field(&at),
            csv_field(&account),
            csv_field(&joined),
            tenure,
            present
        ));
    }
    let filename = format!(
        "member-events-{guild_id}-{}.csv",
        chrono::Local::now().format("%Y-%m-%d")
    );
    common::bytes_response(
        StatusCode::OK,
        "text/csv; charset=utf-8",
        csv.into_bytes(),
        &[(
            "Content-Disposition",
            format!("attachment; filename=\"{filename}\""),
        )],
    )
}

// ------------------------------------------------------------------ leveling / rankings

fn guild_weekly(ctx: &GuildContext) -> Response {
    if !ctx.has(security::LEVELING_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let mut items = Vec::new();
    let mut rank = 0;
    for (id, xp) in state().weekly.sorted() {
        let numeric = match id.parse::<u64>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(member) = guild.members.get(&serenity::all::UserId::new(numeric)) else {
            continue;
        };
        rank += 1;
        items.push(json!({
            "id": id,
            "name": member.display_name(),
            "avatar": member.avatar_url().unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
            "xp": xp,
            "rank": rank,
        }));
    }
    let last_winner = state().weekly.last_winner();
    let winner = last_winner.as_ref().and_then(|id| {
        id.parse::<u64>()
            .ok()
            .and_then(|numeric| guild.members.get(&serenity::all::UserId::new(numeric)))
            .map(|member| member.display_name().to_string())
    });
    let self_id = ctx.member_id();
    let my_xp = state().weekly.xp_for(&self_id);
    let entries = state().weekly.sorted().into_iter().map(|(id, xp)| json!({ "userId": id, "xp": xp })).collect::<Vec<_>>();
    ok(json!({
        "weekStart": state().weekly.week_start(),
        "weekEnd": state().weekly.week_end(),
        "lastWinnerId": last_winner,
        "lastWinnerName": winner,
        "items": items,
        "entries": entries,
        "me": {
            "id": self_id,
            "name": ctx.member_name(),
            "avatar": ctx.avatar(),
            "found": my_xp > 0,
            "rank": state().weekly.rank_for(&self_id),
            "xp": my_xp,
        },
    }))
}

fn guild_invites(ctx: &GuildContext) -> Response {
    if !ctx.has(security::USERS_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let mut entries: Vec<(String, crate::models::InviteEntry)> = state()
        .invites
        .read(|data| data.users.iter().map(|(id, entry)| (id.clone(), entry.clone())).collect());
    entries.sort_by(|a, b| {
        let a_total = a.1.regular + a.1.bonus;
        let b_total = b.1.regular + b.1.bonus;
        b_total.cmp(&a_total).then_with(|| a.0.cmp(&b.0))
    });
    let mut items = Vec::new();
    let mut rank = 0;
    for (id, entry) in entries {
        let numeric = match id.parse::<u64>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(member) = guild.members.get(&serenity::all::UserId::new(numeric)) else {
            continue;
        };
        rank += 1;
        items.push(json!({
            "id": id,
            "regular": entry.regular,
            "leaves": entry.leaves,
            "bonus": entry.bonus,
            "total": entry.regular + entry.bonus,
            "name": member.display_name(),
            "avatar": member.avatar_url().unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
            "rank": rank,
        }));
    }
    ok(json!({ "items": items, "entries": items.clone() }))
}

fn guild_quiz(ctx: &GuildContext) -> Response {
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let mut entries: Vec<(String, crate::models::QuizStats)> = state().quiz.read(|map| {
        map.iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    });
    entries.sort_by(|a, b| b.1.points.cmp(&a.1.points).then_with(|| a.0.cmp(&b.0)));
    let mut items = Vec::new();
    let mut rank = 0;
    for (id, stats) in entries {
        let numeric = match id.parse::<u64>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(member) = guild.members.get(&serenity::all::UserId::new(numeric)) else {
            continue;
        };
        rank += 1;
        items.push(json!({
            "id": id,
            "userId": id,
            "answered": stats.answered,
            "points": stats.points,
            "streak": stats.streak,
            "best": stats.best,
            "name": member.display_name(),
            "avatar": member.avatar_url().unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
            "rank": rank,
        }));
    }
    ok(json!({ "items": items, "entries": items.clone() }))
}

fn guild_coinflip(ctx: &GuildContext) -> Response {
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let mut items = Vec::new();
    let mut rank = 0;
    for entry in state().coinflip.snapshot() {
        let id = str_of(&entry, "id", "");
        let numeric = match id.parse::<u64>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(member) = guild.members.get(&serenity::all::UserId::new(numeric)) else {
            continue;
        };
        rank += 1;
        let mut item = entry;
        if let Some(obj) = item.as_object_mut() {
            obj.insert("name".into(), json!(member.display_name()));
            obj.insert(
                "avatar".into(),
                json!(member
                    .avatar_url()
                    .unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user))),
            );
            obj.insert("rank".into(), json!(rank));
        }
        items.push(item);
    }
    ok(json!({ "items": items, "entries": items.clone() }))
}

async fn leveling_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    if !rest.is_empty() {
        if *method == Method::PATCH {
            return leveling_patch(ctx, rest[0], body).await;
        }
        return method_not_allowed(Some("PATCH"));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, PATCH"));
    }
    if !ctx.has(security::LEVELING_VIEW) {
        return forbidden();
    }
    let guild = &ctx.guild;
    let mut items = Vec::new();
    let mut rank = 0;
    let mut total_xp = 0i64;
    let mut tracked = 0;
    for (id, entry) in state().levels.top_total(100) {
        let numeric = match id.parse::<u64>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let Some(member) = guild.members.get(&serenity::all::UserId::new(numeric)) else {
            continue;
        };
        rank += 1;
        tracked += 1;
        let entry_total = entry.total();
        total_xp += entry_total;
        items.push(json!({
            "id": id,
            "name": member.display_name(),
            "avatar": member.avatar_url().unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
            "rank": rank,
            "totalXp": entry_total,
            "textXpTotal": entry.total_text(),
            "voiceXpTotal": entry.total_voice(),
            "levels": levels_json(&entry),
        }));
    }
    let self_id = ctx.member_id();
    let live = state().levels.snapshot(&self_id);
    let mine = live.unwrap_or_default();
    let ranks = state().levels.rank(&self_id);
    ok(json!({
        "items": items,
        "entries": items,
        "tracked": tracked,
        "totalXp": total_xp,
        "size": state().levels.size(),
        "me": {
            "id": self_id,
            "name": ctx.member_name(),
            "avatar": ctx.avatar(),
            "found": live.is_some() && mine.total() > 0,
            "rank": ranks[0],
            "textRank": ranks[1],
            "voiceRank": ranks[2],
            "totalXp": mine.total(),
            "textXpTotal": mine.total_text(),
            "voiceXpTotal": mine.total_voice(),
            "levels": levels_json(&mine),
        },
    }))
}

async fn leveling_patch(ctx: &GuildContext, user_id: &str, body: &Bytes) -> Response {
    if !ctx.has(security::LEVELING_MANAGE) {
        return forbidden();
    }
    if !valid_id(user_id) {
        return error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "Nie znaleziono użytkownika na serwerze.",
        );
    }
    let exists = ctx
        .guild
        .members
        .get(&serenity::all::UserId::new(user_id.parse::<u64>().unwrap_or(0)))
        .is_some();
    if !exists {
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "Nie znaleziono użytkownika na serwerze.",
            );
        };
        if resolve_member(runtime, &ctx.guild, user_id).await.is_none() {
            return error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "Nie znaleziono użytkownika na serwerze.",
            );
        }
    }
    let payload = match parse_body_object(body) {
        Ok(value) => value,
        Err(resp) => return resp,
    };
    let action = str_of(&payload, "action", "add");
    let mode = str_of(&payload, "mode", "both");
    let amount = clamp_i64(i64_of(&payload, "amount", 0), -1_000_000, 1_000_000);
    let level = clamp_i32(i32_of(&payload, "level", 1), 1, 500);
    let before = state().levels.snapshot(user_id);
    match action.as_str() {
        "set" => {
            if mode != "voice" {
                state().levels.set_level(user_id, true, level);
            }
            if mode != "text" {
                state().levels.set_level(user_id, false, level);
            }
        }
        "reset" => state().levels.reset_levels(user_id),
        _ => {
            if mode != "voice" {
                state().levels.add_xp(user_id, true, amount);
            }
            if mode != "text" {
                state().levels.add_xp(user_id, false, amount);
            }
        }
    }
    state().levels.save();
    let after = state().levels.snapshot(user_id).unwrap_or_default();
    let before_text = before.map(|entry| json_to_string(&levels_json(&entry)));
    let after_text = json_to_string(&levels_json(&after));
    stores::audit_record(
        &ctx.guild_id(),
        &ctx.member_id(),
        &format!("leveling.{action}"),
        "leveling",
        Some(user_id),
        before_text.as_deref(),
        Some(&after_text),
        Some("success"),
        str_opt(&payload, "reason").as_deref(),
    );
    ok(json!({ "levels": levels_json(&after) }))
}

// ------------------------------------------------------------------ wrapped

fn can_view_wrapped(ctx: &GuildContext, target: &str) -> bool {
    if target == ctx.member_id() {
        return true;
    }
    if ctx
        .guild
        .member_permissions(&ctx.member)
        .contains(serenity::all::Permissions::ADMINISTRATOR)
    {
        return true;
    }
    if !crate::config_snapshot().wrapped_allow_other_user {
        return false;
    }
    !state().analytics.is_opted_out(target)
}

async fn wrapped_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
) -> Response {
    if !ctx.has(security::WRAPPED_VIEW) {
        return forbidden();
    }
    let target = query
        .get("user")
        .cloned()
        .unwrap_or_else(|| ctx.member_id());
    if !valid_id(&target) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_user",
            "Nieprawidłowe ID użytkownika.",
        );
    }
    if !can_view_wrapped(ctx, &target) {
        return forbidden();
    }
    let month = query.get("month").and_then(|value| value.parse::<i32>().ok());
    let year = query.get("year").and_then(|value| value.parse::<i32>().ok());
    let period = web_analytics::period_key(query.get("period").map(String::as_str), month, year);
    let guild_id = ctx.guild_id();
    let snapshot = web_analytics::snapshot(
        &guild_id,
        &period,
        month,
        year,
        Some(&target),
        Some(&ctx.guild),
    );
    if rest.first() == Some(&"card") {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let target_info = target
            .parse::<u64>()
            .ok()
            .and_then(|id| ctx.guild.members.get(&serenity::all::UserId::new(id)));
        let name = target_info
            .map(|member| member.display_name().to_string())
            .unwrap_or_else(|| target.clone());
        let period_value = crate::storage::analytics::AnalyticsPeriod::from_key(&period);
        let (card_snapshot, _card_previous) = state()
            .analytics
            .aggregate_with_previous(&guild_id, &period_value, Some(&target));
        let avatar_url = target_info.map(|member| {
            member
                .avatar_url()
                .unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user))
        });
        let avatar = match avatar_url.as_deref() {
            Some(url) => crate::utils::images::load_avatar(url).await,
            None => None,
        };
        let channel_name_for = |channel_id: &Option<String>| -> String {
            channel_id
                .as_deref()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .and_then(|raw| {
                    ctx.guild
                        .viewable_channels
                        .get(&serenity::all::ChannelId::new(raw))
                })
                .map(|channel| channel.base.name.to_string())
                .unwrap_or_default()
        };
        let top_text = channel_name_for(&card_snapshot.target.top_text_channel);
        let top_voice = channel_name_for(&card_snapshot.target.top_voice_channel);
        let personality = crate::ui::wrapped::personality(&card_snapshot.target);
        let png = crate::utils::runtime::render(move || {
            crate::ui::wrapped::render_user_card(
                &name,
                avatar.as_ref(),
                &card_snapshot,
                &personality,
                &top_text,
                &top_voice,
            )
        })
        .await;
        let Some(png) = png else {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "card_unavailable",
                "Nie udało się wygenerować karty.",
            );
        };
        return common::bytes_response(
            StatusCode::OK,
            "image/png",
            png,
            &[("Cache-Control", "private, max-age=60".to_string())],
        );
    }
    if rest.first() == Some(&"publish") {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        if !ctx.has(security::WRAPPED_PUBLISH) {
            return forbidden();
        }
        let settings = crate::config_snapshot();
        let Ok(channel_raw) = settings.wrapped_channel.trim().parse::<u64>() else {
            return error(
                StatusCode::BAD_REQUEST,
                "channel_missing",
                "Kanał Wrapped nie jest ustawiony.",
            );
        };
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "wrapped.publish",
            "wrapped",
            Some(&period),
            None,
            None,
            Some("started"),
            None,
        );
        let snapshot_clone = snapshot.clone();
        tokio::spawn(async move {
            let Some(runtime) = crate::runtime::context() else {
                return;
            };
            let panel = crate::ui::brand("Silly Wrapped")
                .text(format!("## 📊 Podsumowanie serwera\n`📖`〡Okres: **{period}**"))
                .field(
                    "`💬`〡Wiadomości",
                    format!(
                        "**{}**",
                        snapshot_clone
                            .get("totals")
                            .and_then(|totals| totals.get("messages"))
                            .and_then(Value::as_i64)
                            .unwrap_or(0)
                    ),
                )
                .field(
                    "`👥`〡Aktywni",
                    format!(
                        "**{}**",
                        snapshot_clone
                            .get("activeUsers")
                            .and_then(Value::as_i64)
                            .unwrap_or(0)
                    ),
                )
                .footer();
            let mut panel = panel;
            let files = panel.take_files();
            let message = serenity::all::CreateMessage::new()
                .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
                .components(vec![serenity::all::CreateComponent::Container(
                    panel.into_container(),
                )])
                .files(files);
            let _ = serenity::all::GenericChannelId::new(channel_raw)
                .send_message(&runtime.http, message)
                .await;
        });
        return json_response(StatusCode::ACCEPTED, json!({ "status": "accepted" }));
    }
    if rest.first() == Some(&"history") {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let prefix = format!("{guild_id}:");
        let items: Vec<Value> = state().analytics.read(|analytics| {
            analytics
                .published
                .iter()
                .filter(|(key, _)| key.starts_with(&prefix))
                .map(|(key, message_id)| {
                    json!({
                        "period": key.strip_prefix(prefix.as_str()).unwrap_or(key),
                        "messageId": message_id,
                    })
                })
                .collect()
        });
        return ok(json!({ "items": items }));
    }
    let mut result = snapshot;
    if let Some(obj) = result.as_object_mut() {
        obj.insert("targetId".into(), json!(target));
        obj.insert(
            "periodLabel".into(),
            obj.get("period")
                .and_then(|period| period.get("label"))
                .cloned()
                .unwrap_or_else(|| json!(period)),
        );
    }
    ok(result)
}

// ------------------------------------------------------------------ channels / roles

fn protected_channel(settings: &Settings, id: &str) -> bool {
    [
        settings.ticket_channel.as_str(),
        settings.ticket_category.as_str(),
        settings.log_channel.as_str(),
        settings.mod_log_channel.as_str(),
        settings.welcome_channel.as_str(),
        settings.rules_channel.as_str(),
        settings.question_channel.as_str(),
        settings.anime_channel.as_str(),
        settings.voice_counter.as_str(),
        settings.wrapped_channel.as_str(),
        settings.voice_hub.as_str(),
    ]
    .iter()
    .any(|value| !value.trim().is_empty() && *value == id)
}

fn non_max_u16(value: i64, min: i64, max: i64) -> Option<serenity::nonmax::NonMaxU16> {
    let clamped = clamp_i64(value, min, max).max(0) as u16;
    serenity::nonmax::NonMaxU16::new(clamped)
}

async fn channels_api(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let config_manage = ctx.has(security::CONFIG_MANAGE);
    if *method != Method::GET {
        if !config_manage {
            return forbidden();
        }
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "not_ready",
                "Bot nie jest polaczony.",
            );
        };
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if *method == Method::POST {
            let kind = str_of(&payload, "type", "text").to_lowercase();
            let name = str_of(&payload, "name", "").trim().to_string();
            if name.is_empty() || name.chars().count() > 100 {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_name",
                    "Nazwa musi mieć 1-100 znaków.",
                );
            }
            let category_id = str_of(&payload, "categoryId", "");
            let category = if category_id.trim().is_empty() {
                None
            } else {
                match guild_channel(&ctx.guild, &category_id) {
                    Some(channel) if channel.base.kind == serenity::all::ChannelType::Category => {
                        Some(channel.id)
                    }
                    _ => None,
                }
            };
            let channel_type = if kind == "voice" {
                serenity::all::ChannelType::Voice
            } else if kind == "category" {
                serenity::all::ChannelType::Category
            } else {
                serenity::all::ChannelType::Text
            };
            let mut builder = serenity::all::CreateChannel::new(name.clone()).kind(channel_type);
            if let Some(category) = category
                && channel_type != serenity::all::ChannelType::Category
            {
                builder = builder.category(category);
            }
            if channel_type == serenity::all::ChannelType::Text {
                if has_non_null(&payload, "topic") {
                    builder = builder.topic(str_of(&payload, "topic", ""));
                }
                if has_non_null(&payload, "slowmode")
                    && let Some(value) = non_max_u16(i64_of(&payload, "slowmode", 0), 0, 21600)
                {
                    builder = builder.rate_limit_per_user(value);
                }
            }
            if channel_type == serenity::all::ChannelType::Voice
                && has_non_null(&payload, "userLimit")
                && let Some(value) = non_max_u16(i64_of(&payload, "userLimit", 0), 0, 99)
            {
                builder = builder.user_limit(value);
            }
            match ctx.guild.id.create_channel(&runtime.http, builder).await {
                Ok(channel) => {
                    let id = channel.id.get().to_string();
                    stores::audit_record(
                        &ctx.guild_id(),
                        &ctx.member_id(),
                        "channel.create",
                        "channels",
                        Some(&id),
                        None,
                        Some(&format!("{kind}:{name}")),
                        Some("success"),
                        None,
                    );
                    return ok(channel_json(&ctx.guild, &channel));
                }
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
                }
            }
        }
        let id = if *method == Method::DELETE {
            q(query, "id", "").to_string()
        } else {
            str_of(&payload, "id", "")
        };
        let channel = if id.trim().is_empty() {
            None
        } else {
            guild_channel(&ctx.guild, &id).cloned()
        };
        let Some(channel) = channel else {
            return error(
                StatusCode::NOT_FOUND,
                "channel_not_found",
                "Nie znaleziono kanału.",
            );
        };
        if *method == Method::DELETE {
            if protected_channel(&ctx.settings(), &id) {
                return error(
                    StatusCode::BAD_REQUEST,
                    "protected_channel",
                    "Ten kanał jest używany przez konfigurację bota i nie może zostać usunięty.",
                );
            }
            match runtime.http.delete_channel(channel.id.widen(), Some("Panel administracyjny")).await {
                Ok(_) => {
                    stores::audit_record(
                        &ctx.guild_id(),
                        &ctx.member_id(),
                        "channel.delete",
                        "channels",
                        Some(&id),
                        Some(channel.base.name.as_ref()),
                        None,
                        Some("success"),
                        None,
                    );
                    return ok(json!({}));
                }
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
                }
            }
        }
        if *method != Method::PATCH {
            return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
        }
        let name = if has_non_null(&payload, "name") {
            str_of(&payload, "name", "").trim().to_string()
        } else {
            channel.base.name.to_string()
        };
        if name.is_empty() || name.chars().count() > 100 {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_name",
                "Nazwa musi mieć 1-100 znaków.",
            );
        }
        let mut edit = serenity::all::EditChannel::new().name(name.clone());
        if matches!(
            channel.base.kind,
            serenity::all::ChannelType::Text
                | serenity::all::ChannelType::News
                | serenity::all::ChannelType::Forum
        ) {
            if has_non_null(&payload, "topic") {
                edit = edit.topic(str_of(&payload, "topic", ""));
            }
            if has_non_null(&payload, "slowmode")
                && let Some(value) = non_max_u16(i64_of(&payload, "slowmode", 0), 0, 21600)
            {
                edit = edit.rate_limit_per_user(value);
            }
            if has_non_null(&payload, "position") {
                edit = edit.position(clamp_i64(i64_of(&payload, "position", 0), 0, u16::MAX as i64) as u16);
            }
            if has_non_null(&payload, "categoryId") {
                let category = str_of(&payload, "categoryId", "");
                let target = if category.trim().is_empty() {
                    None
                } else {
                    guild_channel(&ctx.guild, &category)
                        .filter(|channel| channel.base.kind == serenity::all::ChannelType::Category)
                        .map(|channel| channel.id)
                };
                edit = edit.category(target);
            }
        } else if channel.base.kind == serenity::all::ChannelType::Voice {
            if has_non_null(&payload, "userLimit")
                && let Some(value) = non_max_u16(i64_of(&payload, "userLimit", 0), 0, 99)
            {
                edit = edit.user_limit(value);
            }
            if has_non_null(&payload, "position") {
                edit = edit.position(clamp_i64(i64_of(&payload, "position", 0), 0, u16::MAX as i64) as u16);
            }
            if has_non_null(&payload, "categoryId") {
                let category = str_of(&payload, "categoryId", "");
                let target = if category.trim().is_empty() {
                    None
                } else {
                    guild_channel(&ctx.guild, &category)
                        .filter(|channel| channel.base.kind == serenity::all::ChannelType::Category)
                        .map(|channel| channel.id)
                };
                edit = edit.category(target);
            }
        }
        match channel.id.edit(&runtime.http, edit).await {
            Ok(updated) => {
                stores::audit_record(
                    &ctx.guild_id(),
                    &ctx.member_id(),
                    "channel.update",
                    "channels",
                    Some(&id),
                    None,
                    Some(&name),
                    Some("success"),
                    None,
                );
                ok(channel_json(&ctx.guild, &updated))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
        }
    } else {
        if !ctx.has(security::DASHBOARD_VIEW) {
            return forbidden();
        }
        let items: Vec<Value> = ctx
            .guild
            .viewable_channels
            .iter()
            .filter(|channel| {
                let perms = ctx.guild.user_permissions_in(*channel, &ctx.member);
                perms.contains(serenity::all::Permissions::VIEW_CHANNEL)
                    || ctx
                        .guild
                        .member_permissions(&ctx.member)
                        .contains(serenity::all::Permissions::ADMINISTRATOR)
            })
            .map(|channel| channel_json(&ctx.guild, channel))
            .collect();
        ok(json!({ "items": items, "channels": items.clone() }))
    }
}

fn bot_can_interact_role(guild: &serenity::all::Guild, role: &serenity::all::Role) -> bool {
    if role.id.get() == guild.id.get() {
        return true;
    }
    let Some(runtime) = crate::runtime::context() else {
        return true;
    };
    let bot_id = runtime.cache.current_user().id;
    let Some(bot_member) = guild.members.get(&bot_id) else {
        return true;
    };
    let highest = bot_member
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .map(|role| role.position)
        .max()
        .unwrap_or(0);
    role.position < highest
}

async fn roles_api(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::USERS_VIEW) && !ctx.has(security::ROLES_MANAGE) {
        return forbidden();
    }
    let manage = ctx.has(security::ROLES_MANAGE);
    if *method != Method::GET {
        if !manage {
            return forbidden();
        }
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "not_ready",
                "Bot nie jest polaczony.",
            );
        };
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if *method == Method::POST {
            let name = str_of(&payload, "name", "").trim().to_string();
            if name.is_empty() || name.chars().count() > 100 {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_name",
                    "Nazwa musi mieć 1-100 znaków.",
                );
            }
            let permissions = security::permission_mask(&ctx.guild, &ctx.member, &payload);
            let color = clamp_i64(i64_of(&payload, "color", 0), 0, 0xFFFFFF) as u32;
            let builder = serenity::all::EditRole::new()
                .name(name.clone())
                .colour(serenity::all::Colour::new(color))
                .hoist(bool_of(&payload, "hoisted", false))
                .mentionable(bool_of(&payload, "mentionable", false))
                .permissions(permissions);
            match ctx.guild.id.create_role(&runtime.http, builder).await {
                Ok(role) => {
                    let id = role.id.get().to_string();
                    stores::audit_record(
                        &ctx.guild_id(),
                        &ctx.member_id(),
                        "role.create",
                        "roles",
                        Some(&id),
                        None,
                        Some(&name),
                        Some("success"),
                        None,
                    );
                    return ok(security::role_json(&ctx.guild, &role));
                }
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
                }
            }
        }
        let id = if *method == Method::DELETE {
            q(query, "id", "").to_string()
        } else {
            str_of(&payload, "id", "")
        };
        let role = id
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|raw| ctx.guild.roles.get(&serenity::all::RoleId::new(raw)).cloned());
        let Some(role) = role else {
            return error(
                StatusCode::NOT_FOUND,
                "role_not_found",
                "Nie znaleziono roli.",
            );
        };
        if *method == Method::DELETE {
            if role.id.get() == ctx.guild.id.get()
                || role.managed()
                || !bot_can_interact_role(&ctx.guild, &role)
                || !security::can_manage_role(&ctx.guild, &ctx.member, &role)
            {
                return error(
                    StatusCode::BAD_REQUEST,
                    "protected_role",
                    "Nie można usunąć tej roli.",
                );
            }
            match ctx
                .guild
                .id
                .delete_role(&runtime.http, role.id, Some("Panel administracyjny"))
                .await
            {
                Ok(_) => {
                    stores::audit_record(
                        &ctx.guild_id(),
                        &ctx.member_id(),
                        "role.delete",
                        "roles",
                        Some(&id),
                        Some(role.name.as_ref()),
                        None,
                        Some("success"),
                        None,
                    );
                    return ok(json!({}));
                }
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
                }
            }
        }
        if *method != Method::PATCH {
            return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
        }
        if role.id.get() == ctx.guild.id.get()
            || role.managed()
            || !bot_can_interact_role(&ctx.guild, &role)
            || !security::can_manage_role(&ctx.guild, &ctx.member, &role)
        {
            return error(
                StatusCode::BAD_REQUEST,
                "protected_role",
                "Nie można edytować tej roli.",
            );
        }
        let mut edit = serenity::all::EditRole::new();
        if has_non_null(&payload, "name") {
            let name = str_of(&payload, "name", role.name.as_ref())
                .trim()
                .to_string();
            if name.is_empty() || name.chars().count() > 100 {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_name",
                    "Nazwa musi mieć 1-100 znaków.",
                );
            }
            edit = edit.name(name);
        }
        if has_non_null(&payload, "color") {
            edit = edit.colour(serenity::all::Colour::new(
                clamp_i64(i64_of(&payload, "color", 0), 0, 0xFFFFFF) as u32,
            ));
        }
        if has_non_null(&payload, "hoisted") {
            edit = edit.hoist(bool_of(&payload, "hoisted", false));
        }
        if has_non_null(&payload, "mentionable") {
            edit = edit.mentionable(bool_of(&payload, "mentionable", false));
        }
        if has_non_null(&payload, "permissions") {
            edit = edit.permissions(security::permission_mask(&ctx.guild, &ctx.member, &payload));
        }
        match ctx.guild.id.edit_role(&runtime.http, role.id, edit).await {
            Ok(updated) => {
                stores::audit_record(
                    &ctx.guild_id(),
                    &ctx.member_id(),
                    "role.update",
                    "roles",
                    Some(&id),
                    None,
                    Some(updated.name.as_ref()),
                    Some("success"),
                    None,
                );
                ok(security::role_json(&ctx.guild, &updated))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
        }
    } else {
        let counts = role_counts(&ctx.guild);
        let items: Vec<Value> = ctx
            .guild
            .roles
            .iter()
            .filter(|role| {
                role.id.get() != ctx.guild.id.get() && bot_can_interact_role(&ctx.guild, role)
            })
            .map(|role| {
                let mut item = security::role_json(&ctx.guild, role);
                if let Some(obj) = item.as_object_mut() {
                    obj.insert(
                        "canManage".into(),
                        json!(manage
                            && !role.managed()
                            && security::can_manage_role(&ctx.guild, &ctx.member, role)),
                    );
                    obj.insert(
                        "memberCount".into(),
                        json!(counts.get(&role.id).copied().unwrap_or(0)),
                    );
                }
                item
            })
            .collect();
        let role_id = q(query, "id", "");
        let mut result = json!({
            "items": items,
            "roles": items,
        });
        if !role_id.trim().is_empty()
            && let Ok(raw) = role_id.parse::<u64>()
        {
            let role_id = serenity::all::RoleId::new(raw);
            let members: Vec<Value> = ctx
                .guild
                .members
                .iter()
                .filter(|member| member.roles.contains(&role_id))
                .take(200)
                .map(|member| {
                    json!({
                        "id": member.user.id.get().to_string(),
                        "name": member.display_name(),
                        "avatar": member.avatar_url().unwrap_or_else(|| crate::utils::interaction::avatar_url(&member.user)),
                    })
                })
                .collect();
            result["members"] = json!(members);
        }
        ok(result)
    }
}

// ------------------------------------------------------------------ users

fn member_online(guild: &serenity::all::Guild, member: &serenity::all::Member) -> bool {
    guild
        .presences
        .get(&member.user.id)
        .map(|presence| presence.status != serenity::all::OnlineStatus::Offline)
        .unwrap_or(false)
}

fn highest_role_position(guild: &serenity::all::Guild, member: &serenity::all::Member) -> i16 {
    member
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .map(|role| role.position)
        .max()
        .unwrap_or(0)
}

fn highest_role_name(guild: &serenity::all::Guild, member: &serenity::all::Member) -> Option<String> {
    member
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .max_by_key(|role| role.position)
        .map(|role| role.name.to_string())
}

fn level_metric(user_id: &str, field: &str) -> i64 {
    let Some(entry) = state().levels.snapshot(user_id) else {
        return 0;
    };
    match field {
        "level" => entry.text_level.max(entry.voice_level) as i64,
        "messages" | "xp" => entry.total(),
        _ => 0,
    }
}

fn query_members(
    guild: &serenity::all::Guild,
    query: &HashMap<String, String>,
) -> Vec<serenity::all::Member> {
    let search = q(query, "query", "").to_lowercase();
    let role_id = q(query, "roleId", "");
    let status = q(query, "status", "");
    let joined_after = q_int(query, "joinedAfter", 0);
    let joined_before = q_int(query, "joinedBefore", 0);
    let mut members: Vec<serenity::all::Member> = guild
        .members
        .iter()
        .filter(|member| !member.user.bot())
        .filter(|member| {
            if role_id.trim().is_empty() {
                true
            } else {
                member
                    .roles
                    .iter()
                    .any(|role| role.get().to_string() == role_id.trim())
            }
        })
        .filter(|member| match status {
            "online" => member_online(guild, member),
            "offline" => !member_online(guild, member),
            _ => true,
        })
        .filter(|member| {
            let joined = member.joined_at.map(|time| time.unix_timestamp()).unwrap_or(0);
            (joined_after <= 0 || joined >= joined_after)
                && (joined_before <= 0 || joined <= joined_before)
        })
        .filter(|member| {
            search.is_empty()
                || member.display_name().to_lowercase().contains(&search)
                || member.user.id.get().to_string().contains(&search)
        })
        .cloned()
        .collect();
    let default_sorts = format!("{}:desc", q(query, "sort", "role"));
    let sorts_raw = q(query, "sorts", "").trim().to_string();
    let sorts = if sorts_raw.is_empty() {
        default_sorts
    } else {
        sorts_raw
    };
    let criteria: Vec<(String, bool)> = sorts
        .split(',')
        .filter_map(|token| {
            let token = token.trim();
            if token.is_empty() {
                return None;
            }
            let (field, direction) = token
                .split_once(':')
                .map(|(field, direction)| (field.trim(), direction.trim()))
                .unwrap_or((token, "desc"));
            let desc = !direction.eq_ignore_ascii_case("asc");
            Some((field.to_string(), desc))
        })
        .collect();
    let criteria = if criteria.is_empty() {
        vec![("role".to_string(), true)]
    } else {
        criteria
    };
    members.sort_by(|left, right| {
        for (field, descending) in &criteria {
            let ordering = match field.as_str() {
                "name" => left
                    .display_name()
                    .to_lowercase()
                    .cmp(&right.display_name().to_lowercase()),
                "joined" => left
                    .joined_at
                    .map(|time| time.unix_timestamp())
                    .unwrap_or(0)
                    .cmp(
                        &right
                            .joined_at
                            .map(|time| time.unix_timestamp())
                            .unwrap_or(0),
                    ),
                "messages" | "level" | "xp" => {
                    level_metric(&left.user.id.get().to_string(), field).cmp(&level_metric(
                        &right.user.id.get().to_string(),
                        field,
                    ))
                }
                "online" => (if member_online(guild, left) { 1 } else { 0 })
                    .cmp(&(if member_online(guild, right) { 1 } else { 0 })),
                _ => highest_role_position(guild, left)
                    .cmp(&highest_role_position(guild, right)),
            };
            let ordering = if *descending {
                ordering.reverse()
            } else {
                ordering
            };
            if ordering != std::cmp::Ordering::Equal {
                return ordering;
            }
        }
        left.user.id.get().cmp(&right.user.id.get())
    });
    members
}

async fn users_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if rest.is_empty() {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        if !ctx.has(security::USERS_VIEW) {
            return forbidden();
        }
        let page = q_int(query, "page", 1).max(1) as usize;
        let limit = clamp_i64(q_int(query, "limit", 25), 1, 100) as usize;
        let members = query_members(&ctx.guild, query);
        let total = members.len();
        let from = ((page - 1) * limit).min(total);
        let to = (from + limit).min(total);
        let items: Vec<Value> = members[from..to]
            .iter()
            .map(|member| member_summary(&ctx.guild, member))
            .collect();
        return ok(json!({
            "page": page,
            "limit": limit,
            "total": total,
            "serverMembers": ctx.guild.member_count.get(),
            "cachedMembers": ctx.guild.members.len(),
            "cacheComplete": ctx.guild.members.len() >= ctx.guild.member_count.get() as usize,
            "items": items,
            "users": items,
        }));
    }
    let first = rest[0];
    if first == "export" {
        if rest.get(1) == Some(&"jobs") {
            if *method != Method::POST {
                return method_not_allowed(Some("POST"));
            }
            return queue_users_export(ctx, query, body).await;
        }
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        return users_export(ctx, query);
    }
    if first == "bulk" {
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        return bulk_users(ctx, body).await;
    }
    let user_id = first;
    if rest.len() == 1 && *method == Method::GET {
        return user_detail(ctx, user_id).await;
    }
    let action = rest.get(1).copied().unwrap_or("profile");
    user_admin(ctx, method, user_id, action, query, body).await
}

fn users_export(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    if !ctx.has(security::USERS_VIEW) {
        return forbidden();
    }
    let members = query_members(&ctx.guild, query);
    let mut csv = String::from("\u{FEFF}");
    csv.push_str("user_id,name,online,joined_at,highest_role,text_level,voice_level,xp\n");
    for member in &members {
        let entry = state().levels.snapshot(&member.user.id.get().to_string());
        let joined = member.joined_at.map(|time| time.unix_timestamp()).unwrap_or(0);
        let joined_text = chrono::DateTime::<chrono::Utc>::from_timestamp(joined, 0)
            .map(|d| d.to_rfc3339())
            .unwrap_or_default();
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            csv_field(&member.user.id.get().to_string()),
            csv_field(member.display_name()),
            member_online(&ctx.guild, member),
            csv_field(&joined_text),
            csv_field(&highest_role_name(&ctx.guild, member).unwrap_or_default()),
            entry.as_ref().map(|entry| entry.text_level).unwrap_or(0),
            entry.as_ref().map(|entry| entry.voice_level).unwrap_or(0),
            entry.as_ref().map(|entry| entry.total()).unwrap_or(0),
        ));
    }
    let filename = format!(
        "users-{}-{}.csv",
        ctx.guild_id(),
        chrono::Local::now().format("%Y-%m-%d")
    );
    stores::audit_record(
        &ctx.guild_id(),
        &ctx.member_id(),
        "users.export",
        "users",
        None,
        None,
        Some(&format!("rows={}", members.len())),
        Some("success"),
        None,
    );
    common::bytes_response(
        StatusCode::OK,
        "text/csv; charset=utf-8",
        csv.into_bytes(),
        &[(
            "Content-Disposition",
            format!("attachment; filename=\"{filename}\""),
        )],
    )
}

fn job_notify_done(
    guild_id: &str,
    user_id: &str,
    job_id: &str,
    status: &str,
    result: &str,
    error: &str,
) {
    let success = status == "succeeded";
    let cancelled = status == "cancelled";
    let title = if success {
        "Eksport zakończony"
    } else if cancelled {
        "Eksport anulowany"
    } else {
        "Eksport nie powiódł się"
    };
    let level = if success {
        "success"
    } else if cancelled {
        "warning"
    } else {
        "error"
    };
    let detail = if success {
        format!("Plik CSV jest gotowy do pobrania. {result}")
    } else if cancelled {
        "Zadanie zostało anulowane.".to_string()
    } else {
        error.to_string()
    };
    stores::notification_add(
        guild_id,
        user_id,
        "job",
        level,
        title,
        &detail,
        "Eksport użytkowników",
        "/jobs",
        &format!("job:{job_id}:done"),
        true,
    );
    stores::notification_save();
}

async fn queue_users_export(
    ctx: &GuildContext,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::USERS_VIEW) {
        return forbidden();
    }
    let mut params = query.clone();
    if !body.iter().all(|byte| byte.is_ascii_whitespace()) {
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if let Some(obj) = payload.as_object() {
            for (key, value) in obj {
                if !value.is_null()
                    && let Some(text) = string_value(value)
                {
                    params.insert(key.clone(), text);
                }
            }
        }
    }
    let guild_id = ctx.guild_id();
    let user_id = ctx.member_id();
    let job = stores::job_create("users.export", &guild_id, &user_id);
    let job_id = str_of(&job, "id", "");
    stores::audit_record(
        &guild_id,
        &user_id,
        "users.export.job",
        "users",
        None,
        None,
        Some(&format!("job={job_id}")),
        Some("success"),
        None,
    );
    stores::notification_add(
        &guild_id,
        &user_id,
        "job",
        "info",
        "Eksport uruchomiony w tle",
        &format!("Zadanie {job_id} będzie kontynuowane po zamknięciu karty."),
        "Eksport użytkowników",
        "/jobs",
        &format!("job:{job_id}"),
        true,
    );
    stores::notification_save();
    let failed = str_of(&job, "status", "") == "failed";
    if !failed && !job_id.is_empty() {
        let guild = ctx.guild.clone();
        let guild_id_clone = guild_id.clone();
        let user_id_clone = user_id.clone();
        let job_id_clone = job_id.clone();
        tokio::spawn(async move {
            stores::job_start(&job_id_clone);
            let members = query_members(&guild, &params);
            let total = members.len();
            let folder = stores::exports_folder();
            let filename = format!("users-{guild_id_clone}-{job_id_clone}.csv");
            let path = folder.join(&filename);
            stores::job_set_field(&job_id_clone, "resultFile", json!(filename));
            stores::job_progress(&job_id_clone, 2, "Przygotowywanie eksportu.");
            let mut csv = String::from("\u{FEFF}");
            csv.push_str("user_id,name,online,joined_at,highest_role,text_level,voice_level,xp\n");
            for (index, member) in members.iter().enumerate() {
                if stores::job_checkpoint(&job_id_clone).is_err() {
                    let _ = tokio::fs::remove_file(&path).await;
                    stores::job_finish(&job_id_clone, "cancelled", Some("Zadanie anulowane."), None);
                    job_notify_done(
                        &guild_id_clone,
                        &user_id_clone,
                        &job_id_clone,
                        "cancelled",
                        "",
                        "",
                    );
                    return;
                }
                let entry = state().levels.snapshot(&member.user.id.get().to_string());
                let joined = member.joined_at.map(|time| time.unix_timestamp()).unwrap_or(0);
                let joined_text = chrono::DateTime::<chrono::Utc>::from_timestamp(joined, 0)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default();
                csv.push_str(&format!(
                    "{},{},{},{},{},{},{},{}\n",
                    csv_field(&member.user.id.get().to_string()),
                    csv_field(member.display_name()),
                    member_online(&guild, member),
                    csv_field(&joined_text),
                    csv_field(&highest_role_name(&guild, member).unwrap_or_default()),
                    entry.as_ref().map(|entry| entry.text_level).unwrap_or(0),
                    entry.as_ref().map(|entry| entry.voice_level).unwrap_or(0),
                    entry.as_ref().map(|entry| entry.total()).unwrap_or(0),
                ));
                let index = index + 1;
                if index % 25 == 0 || index == total {
                    let percent = if total == 0 {
                        95
                    } else {
                        5 + (index as i64 * 90 / total as i64) as i32
                    };
                    stores::job_progress(
                        &job_id_clone,
                        percent,
                        &format!("Zapisano {index} z {total} rekordów."),
                    );
                }
            }
            if let Err(err) = tokio::fs::write(&path, csv).await {
                let _ = tokio::fs::remove_file(&path).await;
                stores::job_finish(
                    &job_id_clone,
                    "failed",
                    None,
                    Some(&err.to_string()),
                );
                job_notify_done(
                    &guild_id_clone,
                    &user_id_clone,
                    &job_id_clone,
                    "failed",
                    "",
                    &err.to_string(),
                );
                return;
            }
            let result = format!("rows={total}");
            stores::job_set_field(&job_id_clone, "result", json!(result));
            let message = format!("Eksport gotowy: {total} rekordów.");
            stores::job_progress(&job_id_clone, 100, &message);
            stores::job_finish(&job_id_clone, "succeeded", Some(&message), None);
            job_notify_done(
                &guild_id_clone,
                &user_id_clone,
                &job_id_clone,
                "succeeded",
                &format!("rows={total}"),
                "",
            );
        });
    }
    let public = stores::job_find(&guild_id, &user_id, &job_id).unwrap_or(job);
    json_response(
        StatusCode::ACCEPTED,
        json!({ "job": public, "jobId": job_id }),
    )
}

async fn bulk_users(ctx: &GuildContext, body: &Bytes) -> Response {
    let payload = match parse_body_object(body) {
        Ok(value) => value,
        Err(resp) => return resp,
    };
    let action = str_of(&payload, "action", "");
    if !ctx.has(security::USERS_MANAGE) && !ctx.has(security::LEVELING_MANAGE) {
        return forbidden();
    }
    let Some(items) = payload.get("userIds").and_then(Value::as_array) else {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_users",
            "Brak listy użytkowników.",
        );
    };
    let mut user_ids: Vec<String> = Vec::new();
    for item in items {
        if let Some(id) = string_value(item)
            && valid_id(&id) && !user_ids.contains(&id) && user_ids.len() < 100 {
                user_ids.push(id);
            }
    }
    if user_ids.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_users",
            "Lista użytkowników jest pusta.",
        );
    }
    let allowed = [
        "leveling.add",
        "leveling.subtract",
        "leveling.reset",
        "role.add",
        "role.remove",
    ];
    if !allowed.contains(&action.as_str()) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_action",
            "Nieznana operacja masowa.",
        );
    }
    let runtime = crate::runtime::context();
    let role_id_value = str_of(&payload, "roleId", "");
    let role = if role_id_value.trim().is_empty() {
        None
    } else {
        role_id_value
            .parse::<u64>()
            .ok()
            .and_then(|raw| ctx.guild.roles.get(&serenity::all::RoleId::new(raw)).cloned())
    };
    if action.starts_with("role.")
        && (role.is_none()
            || role
                .as_ref()
                .is_some_and(|role| {
                    role.id.get() == ctx.guild.id.get()
                        || role.managed()
                        || !bot_can_interact_role(&ctx.guild, role)
                        || !security::can_assign_role(&ctx.guild, &ctx.member, role)
                }))
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_role",
            "Nie można użyć wybranej roli.",
        );
    }
    if action.starts_with("leveling.") && !ctx.has(security::LEVELING_MANAGE) {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Brak uprawnień do poziomów.",
        );
    }
    let mut updated = 0i64;
    let mut failed: Vec<String> = Vec::new();
    for id in &user_ids {
        let member = if let Some(runtime) = runtime {
            resolve_member(runtime, &ctx.guild, id).await
        } else {
            id.parse::<u64>()
                .ok()
                .and_then(|numeric| ctx.guild.members.get(&serenity::all::UserId::new(numeric)))
                .cloned()
        };
        let Some(member) = member else {
            failed.push(id.clone());
            continue;
        };
        match action.as_str() {
            "leveling.add" | "leveling.subtract" => {
                let mut amount = i64_of(&payload, "amount", 0);
                if action == "leveling.subtract" {
                    amount = -amount;
                }
                let mode = str_of(&payload, "mode", "both");
                if mode != "voice" {
                    state().levels.add_xp(id, true, amount);
                }
                if mode != "text" {
                    state().levels.add_xp(id, false, amount);
                }
                updated += 1;
            }
            "leveling.reset" => {
                state().levels.reset_levels(id);
                updated += 1;
            }
            "role.add" => {
                if !ctx.has(security::USERS_MANAGE)
                    || !security::can_manage_member(&ctx.guild, &ctx.member, &member)
                {
                    failed.push(id.clone());
                    continue;
                }
                let Some(runtime) = runtime else {
                    failed.push(id.clone());
                    continue;
                };
                let role = role.as_ref().expect("role");
                match ctx
                    .guild
                    .id
                    .add_member_role(
                        &runtime.http,
                        member.user.id,
                        role.id,
                        Some("Panel administracyjny: operacja masowa"),
                    )
                    .await
                {
                    Ok(_) => updated += 1,
                    Err(_) => failed.push(id.clone()),
                }
            }
            "role.remove" => {
                if !ctx.has(security::USERS_MANAGE)
                    || !security::can_manage_member(&ctx.guild, &ctx.member, &member)
                {
                    failed.push(id.clone());
                    continue;
                }
                let Some(runtime) = runtime else {
                    failed.push(id.clone());
                    continue;
                };
                let role = role.as_ref().expect("role");
                match ctx
                    .guild
                    .id
                    .remove_member_role(
                        &runtime.http,
                        member.user.id,
                        role.id,
                        Some("Panel administracyjny: operacja masowa"),
                    )
                    .await
                {
                    Ok(_) => updated += 1,
                    Err(_) => failed.push(id.clone()),
                }
            }
            _ => {}
        }
    }
    if action.starts_with("leveling.") {
        state().levels.save();
    }
    stores::audit_record(
        &ctx.guild_id(),
        &ctx.member_id(),
        &format!("users.bulk.{action}"),
        "users",
        None,
        None,
        Some(&format!("updated={updated}, failed={}", failed.len())),
        Some("success"),
        None,
    );
    ok(json!({ "updated": updated, "failed": failed }))
}

async fn resolve_target_member(ctx: &GuildContext, user_id: &str) -> Option<serenity::all::Member> {
    let numeric = user_id.parse::<u64>().ok()?;
    let id = serenity::all::UserId::new(numeric);
    if let Some(member) = ctx.guild.members.get(&id) {
        return Some(member.clone());
    }
    let runtime = crate::runtime::context()?;
    runtime.http.get_member(ctx.guild.id, id).await.ok()
}

async fn user_detail(ctx: &GuildContext, user_id: &str) -> Response {
    if !ctx.has(security::USERS_VIEW) {
        return forbidden();
    }
    if !valid_id(user_id) {
        return error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "Nie znaleziono użytkownika.",
        );
    }
    let Some(member) = resolve_target_member(ctx, user_id).await else {
        return error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "Nie znaleziono użytkownika.",
        );
    };
    let guild = &ctx.guild;
    let settings = ctx.settings();
    let mut result = member_summary(guild, &member);
    let user = &member.user;
    let tag = user
        .discriminator
        .map(|discriminator| format!("{}#{:04}", user.name, discriminator.get()))
        .unwrap_or_else(|| user.name.to_string());
    let timed_out_end = member
        .communication_disabled_until
        .map(|time| time.unix_timestamp())
        .filter(|end| *end > now())
        .unwrap_or(0);
    let roles: Vec<Value> = member
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .map(|role| security::role_json(guild, role))
        .collect();
    let permissions: Vec<String> = security::permissions_for(guild, &member, &settings)
        .into_iter()
        .map(str::to_string)
        .collect();
    let entry = state().levels.snapshot(user_id).unwrap_or_default();
    let ranks = state().levels.rank(user_id);
    let level_total = json!({
        "textXp": entry.total_text(),
        "voiceXp": entry.total_voice(),
        "xp": entry.total(),
        "textNext": crate::storage::xp_needed(entry.text_level),
        "voiceNext": crate::storage::xp_needed(entry.voice_level),
    });
    let weekly_last = state().weekly.last_winner();
    let weekly_winner_name = weekly_last.as_ref().and_then(|id| {
        id.parse::<u64>()
            .ok()
            .and_then(|numeric| guild.members.get(&serenity::all::UserId::new(numeric)))
            .map(|member| member.display_name().to_string())
    });
    let coinflip = state().coinflip.find(user_id);
    let coin_json = json!({
        "flips": coinflip.as_ref().map(|coin| coin.flips).unwrap_or(0),
        "guesses": coinflip.as_ref().map(|coin| coin.guesses).unwrap_or(0),
        "wins": coinflip.as_ref().map(|coin| coin.wins).unwrap_or(0),
        "streak": coinflip.as_ref().map(|coin| coin.streak).unwrap_or(0),
        "best": coinflip.as_ref().map(|coin| coin.best).unwrap_or(0),
        "rank": state().coinflip.rank(user_id),
        "accuracy": coinflip.as_ref().filter(|coin| coin.guesses > 0).map(|coin| {
            ((coin.wins as f64 * 1000.0) / coin.guesses as f64).round() / 10.0
        }).unwrap_or(0.0),
    });
    let quiz_stats = state().quiz.read(|map| map.get(user_id).cloned().unwrap_or_default());
    let quiz_rank = {
        let mut list: Vec<(String, i64)> = state()
            .quiz
            .read(|map| map.iter().map(|(id, stats)| (id.clone(), stats.points)).collect());
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list.iter().position(|(id, _)| id == user_id).map(|i| i + 1).unwrap_or(0)
    };
    let quiz_json = json!({
        "answered": quiz_stats.answered,
        "points": quiz_stats.points,
        "streak": quiz_stats.streak,
        "best": quiz_stats.best,
        "rank": quiz_rank,
    });
    let invite_entry = state()
        .invites
        .read(|data| data.users.get(user_id).cloned().unwrap_or_default());
    let invite_total = invite_entry.regular + invite_entry.bonus;
    let invite_rank = state().invites.read(|data| {
        let better = data
            .users
            .values()
            .filter(|entry| entry.regular + entry.bonus > invite_total)
            .count();
        better + 1
    });
    let invite_json = json!({
        "regular": invite_entry.regular,
        "leaves": invite_entry.leaves,
        "bonus": invite_entry.bonus,
        "total": invite_total,
        "rank": invite_rank,
    });
    let warnings = state()
        .warnings
        .read(|map| map.get(user_id).cloned().unwrap_or_default());
    let mut tickets = Vec::new();
    if let Ok(category_id) = settings.ticket_category.trim().parse::<u64>() {
        let category_id = serenity::all::ChannelId::new(category_id);
        for channel in guild.viewable_channels.iter() {
            if channel.parent_id != Some(category_id) {
                continue;
            }
            let Some(topic) = channel.topic.as_ref().map(|topic| topic.to_string()) else {
                continue;
            };
            if !topic.starts_with("creator:") {
                continue;
            }
            let creators: Vec<&str> = topic["creator:".len()..].split(',').collect();
            if !creators.contains(&user_id) {
                continue;
            }
            tickets.push(json!({
                "id": channel.id.get().to_string(),
                "name": channel.base.name.to_string(),
                "topic": topic,
                "created": channel.id.created_at().unix_timestamp(),
            }));
        }
    }
    let suggestions: Vec<Value> = state().suggestions.read(|map| {
        map.iter()
            .filter(|(_, suggestion)| suggestion.author == user_id)
            .filter_map(|(id, suggestion)| {
                let mut value = serde_json::to_value(suggestion).ok()?;
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("id".into(), json!(id));
                }
                Some(value)
            })
            .collect()
    });
    let polls: Vec<Value> = state().polls.read(|map| {
        map.iter()
            .filter(|(_, poll)| poll.votes.iter().any(|voters| voters.contains(&user_id.to_string())))
            .map(|(id, poll)| {
                let voted_option = poll
                    .votes
                    .iter()
                    .position(|voters| voters.contains(&user_id.to_string()));
                json!({
                    "id": id,
                    "question": poll.question,
                    "options": poll.options,
                    "votes": poll.votes,
                    "author": poll.author,
                    "createdAt": poll.created_at,
                    "votedOption": voted_option,
                })
            })
            .collect()
    });
    let giveaways: Vec<Value> = state().giveaways.read(|map| {
        map.iter()
            .filter(|(_, giveaway)| giveaway.participants.contains(&user_id.to_string()))
            .map(|(id, giveaway)| {
                json!({
                    "id": id,
                    "channelId": giveaway.channel_id,
                    "prize": giveaway.prize,
                    "organizer": giveaway.organizer,
                    "endUnix": giveaway.end_unix,
                    "participants": giveaway.participants,
                })
            })
            .collect()
    });
    let giveaway_history: Vec<Value> = state().giveaway_history.read(|map| { map.values().filter(|entry| entry.participants.contains(&user_id.to_string()) || entry.winner == user_id).filter_map(|entry| serde_json::to_value(entry).ok()).collect() });
    let mut audit_items = stores::audit_list_target(&ctx.guild_id(), user_id, 100);
    for item in audit_items.iter_mut() {
        let actor_id = str_of(item, "actorId", "");
        if let Ok(actor_id) = actor_id.parse::<u64>()
            && let Some(actor) = guild.members.get(&serenity::all::UserId::new(actor_id))
            && let Some(obj) = item.as_object_mut()
        {
            obj.insert("actorName".into(), json!(actor.display_name()));
        }
    }
    let analytics_snapshot = web_analytics::snapshot(
        &ctx.guild_id(),
        "this_month",
        None,
        None,
        Some(user_id),
        Some(guild),
    );
    if let Some(obj) = result.as_object_mut() {
        obj.insert("username".into(), json!(user.name.to_string()));
        obj.insert(
            "globalName".into(),
            user.global_name
                .as_ref()
                .map(|name| json!(name.to_string()))
                .unwrap_or(Value::Null),
        );
        obj.insert("tag".into(), json!(tag));
        obj.insert(
            "nickname".into(),
            member
                .nick
                .as_ref()
                .map(|nick| json!(nick.to_string()))
                .unwrap_or(Value::Null),
        );
        obj.insert("displayName".into(), json!(member.display_name()));
        obj.insert("profileUrl".into(), json!(format!("https://discord.com/users/{user_id}")));
        obj.insert("createdAt".into(), json!(user.id.created_at().unix_timestamp()));
        obj.insert("isBot".into(), json!(user.bot()));
        obj.insert("timedOut".into(), json!(timed_out_end > 0));
        obj.insert("timeoutEnd".into(), json!(timed_out_end));
        obj.insert("roles".into(), json!(roles));
        obj.insert("permissions".into(), json!(permissions));
        obj.insert(
            "level".into(),
            json!(security::level_for(guild, Some(&member), &settings)),
        );
        obj.insert("levels".into(), levels_json(&entry));
        obj.insert("ranks".into(), json!([ranks[0], ranks[1], ranks[2]]));
        obj.insert("levelTotals".into(), level_total);
        obj.insert("weekly".into(), json!({
            "xp": state().weekly.xp_for(user_id),
            "rank": state().weekly.rank_for(user_id),
            "weekStart": state().weekly.week_start(),
            "weekEnd": state().weekly.week_end(),
            "lastWinnerId": weekly_last,
            "lastWinnerName": weekly_winner_name,
        }));
        obj.insert("coinflip".into(), coin_json);
        obj.insert("quiz".into(), quiz_json);
        obj.insert("invites".into(), invite_json);
        obj.insert("inviteCodes".into(), json!([]));
        obj.insert("warnings".into(), json!(warnings));
        obj.insert("tickets".into(), json!(tickets));
        obj.insert("suggestions".into(), json!(suggestions));
        obj.insert("polls".into(), json!(polls));
        obj.insert("giveaways".into(), json!(giveaways));
        obj.insert("giveawayHistory".into(), json!(giveaway_history));
        obj.insert("audit".into(), json!(audit_items));
        obj.insert("analytics".into(), analytics_snapshot.clone());
        obj.insert("wrapped".into(), analytics_snapshot);
    }
    ok(result)
}

fn user_admin_snapshot(_guild: &serenity::all::Guild, member: &serenity::all::Member) -> Value {
    let roles: Vec<String> = member
        .roles
        .iter()
        .map(|role| role.get().to_string())
        .collect();
    json!({
        "nickname": member.nick.as_ref().map(|nick| nick.to_string()),
        "roles": roles,
    })
}

fn audit_user_change(
    ctx: &GuildContext,
    user_id: &str,
    action: &str,
    before: Option<&Value>,
    after: Option<&Value>,
    reason: Option<&str>,
) {
    stores::audit_record(
        &ctx.guild_id(),
        &ctx.member_id(),
        action,
        "users",
        Some(user_id),
        before.map(json_to_string).as_deref(),
        after.map(json_to_string).as_deref(),
        Some("success"),
        reason,
    );
}

async fn user_admin(
    ctx: &GuildContext,
    method: &Method,
    user_id: &str,
    action: &str,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !valid_id(user_id) {
        return error(
            StatusCode::NOT_FOUND,
            "user_not_found",
            "Nie znaleziono użytkownika.",
        );
    }
    let guild_id = ctx.guild_id();
    let actor_id = ctx.member_id();
    let numeric_user_id = user_id.parse::<u64>().unwrap_or(0);
    let user_id_obj = serenity::all::UserId::new(numeric_user_id);
    if action == "unban" {
        if !ctx.has(security::MODERATION_MANAGE) {
            return forbidden();
        }
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let reason = str_of(&payload, "reason", "");
        let Some(runtime) = crate::runtime::context() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "not_ready", "Bot nie jest polaczony.");
        };
        let reason_text = if reason.trim().is_empty() {
            "Panel administracyjny".to_string()
        } else {
            reason
        };
        match ctx
            .guild
            .id
            .unban(&runtime.http, user_id_obj, Some(&reason_text))
            .await
        {
            Ok(_) => {
                stores::audit_record(
                    &guild_id,
                    &actor_id,
                    "user.unban",
                    "moderation",
                    Some(user_id),
                    None,
                    None,
                    Some("success"),
                    Some(&reason_text),
                );
                ok(json!({}))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
        }
    } else if action == "rankcard" {
        if !ctx.has(security::USERS_VIEW) {
            return forbidden();
        }
        let Some(member) = resolve_target_member(ctx, user_id).await else {
            return error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "Nie znaleziono użytkownika.",
            );
        };
        let entry = state().levels.snapshot(user_id).unwrap_or_default();
        let ranks = state().levels.rank(user_id);
        let avatar = crate::utils::images::load_avatar(&member.avatar_url().unwrap_or_else(|| {
            crate::utils::interaction::avatar_url(&member.user)
        }))
        .await;
        let name = member.display_name().to_string();
        let handle = member.user.name.to_string();
        let png = crate::utils::runtime::render(move || {
            crate::ui::card::render_rank(
                &name,
                &handle,
                entry.text_level,
                entry.text_xp,
                entry.voice_level,
                entry.voice_xp,
                ranks[0],
                ranks[1],
                ranks[2],
                avatar.as_ref(),
            )
        })
        .await;
        let Some(png) = png else {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "card_unavailable",
                "Nie udało się wygenerować karty.",
            );
        };
        common::bytes_response(StatusCode::OK, "image/png", png, &[])
    } else if action == "history" {
        if !ctx.has(security::AUDIT_VIEW) {
            return forbidden();
        }
        let mut items = stores::audit_list_target(&guild_id, user_id, 100);
        for item in items.iter_mut() {
            let actor = str_of(item, "actorId", "");
            if let Ok(actor) = actor.parse::<u64>()
                && let Some(member) = ctx.guild.members.get(&serenity::all::UserId::new(actor))
                && let Some(obj) = item.as_object_mut()
            {
                obj.insert("actorName".into(), json!(member.display_name()));
            }
        }
        ok(json!({ "items": items }))
    } else if action == "analytics" {
        if !ctx.has(security::CONFIG_MANAGE) {
            return forbidden();
        }
        if *method != Method::DELETE {
            return method_not_allowed(Some("DELETE"));
        }
        state().analytics.delete_user(&guild_id, user_id);
        state().analytics.save();
        stores::audit_record(
            &guild_id,
            &actor_id,
            "user.analytics.delete",
            "analytics",
            Some(user_id),
            None,
            None,
            Some("success"),
            Some("Usunięcie danych analitycznych użytkownika"),
        );
        ok(json!({}))
    } else {
        let Some(member) = resolve_target_member(ctx, user_id).await else {
            return error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "Nie znaleziono użytkownika.",
            );
        };
        if !ctx.has(security::USERS_MANAGE)
            || !security::can_manage_member(&ctx.guild, &ctx.member, &member)
        {
            return forbidden();
        }
        let payload = if body.iter().all(|byte| byte.is_ascii_whitespace()) && *method == Method::GET {
            json!({})
        } else {
            match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            }
        };
        let reason = str_opt(&payload, "reason");
        let before = user_admin_snapshot(&ctx.guild, &member);
        match action {
            "profile" => {
                if *method != Method::PATCH && *method != Method::POST {
                    return method_not_allowed(Some("PATCH, POST"));
                }
                let nickname = if has_non_null(&payload, "nickname") {
                    str_of(&payload, "nickname", "").trim().to_string()
                } else {
                    String::new()
                };
                if nickname.chars().count() > 32 {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_nickname",
                        "Nick może mieć maksymalnie 32 znaki.",
                    );
                }
                let Some(runtime) = crate::runtime::context() else {
                    return error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "not_ready",
                        "Bot nie jest polaczony.",
                    );
                };
                let edit = serenity::all::EditMember::new()
                    .nickname(nickname)
                    .audit_log_reason("Panel administracyjny");
                match ctx
                    .guild
                    .id
                    .edit_member(&runtime.http, member.user.id, edit)
                    .await
                {
                    Ok(updated) => {
                        let after = user_admin_snapshot(&ctx.guild, &updated);
                        audit_user_change(ctx, user_id, "user.nickname", Some(&before), Some(&after), reason.as_deref());
                        ok(json!({
                            "ok": true,
                            "nickname": updated.nick.as_ref().map(|nick| nick.to_string()),
                        }))
                    }
                    Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
                }
            }
            "roles" => {
                if *method != Method::PUT && *method != Method::PATCH {
                    return method_not_allowed(Some("PUT, PATCH"));
                }
                let Some(list) = payload.get("roles").and_then(Value::as_array) else {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_roles",
                        "Pole roles musi być tablicą ID.",
                    );
                };
                let mut requested: Vec<serenity::all::RoleId> = Vec::new();
                for element in list {
                    let raw = string_value(element).unwrap_or_default();
                    let role = raw
                        .parse::<u64>()
                        .ok()
                        .and_then(|raw| ctx.guild.roles.get(&serenity::all::RoleId::new(raw)).cloned());
                    let Some(role) = role else {
                        return error(
                            StatusCode::BAD_REQUEST,
                            "invalid_role",
                            "Nie można przypisać wybranej roli.",
                        );
                    };
                    if role.id.get() == ctx.guild.id.get()
                        || role.managed()
                        || !bot_can_interact_role(&ctx.guild, &role)
                        || !security::can_assign_role(&ctx.guild, &ctx.member, &role)
                    {
                        return error(
                            StatusCode::BAD_REQUEST,
                            "invalid_role",
                            "Nie można przypisać wybranej roli.",
                        );
                    }
                    if !requested.contains(&role.id) {
                        requested.push(role.id);
                    }
                }
                for role_id in member.roles.iter() {
                    if let Some(role) = ctx.guild.roles.get(role_id)
                        && role.managed()
                        && !requested.contains(role_id)
                    {
                        requested.push(*role_id);
                    }
                }
                let Some(runtime) = crate::runtime::context() else {
                    return error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "not_ready",
                        "Bot nie jest polaczony.",
                    );
                };
                let edit = serenity::all::EditMember::new()
                    .roles(requested)
                    .audit_log_reason("Panel administracyjny");
                match ctx
                    .guild
                    .id
                    .edit_member(&runtime.http, member.user.id, edit)
                    .await
                {
                    Ok(updated) => {
                        let after = user_admin_snapshot(&ctx.guild, &updated);
                        audit_user_change(ctx, user_id, "user.roles", Some(&before), Some(&after), reason.as_deref());
                        let roles: Vec<Value> = updated
                            .roles
                            .iter()
                            .filter_map(|role_id| ctx.guild.roles.get(role_id))
                            .map(|role| security::role_json(&ctx.guild, role))
                            .collect();
                        ok(json!({ "ok": true, "roles": roles }))
                    }
                    Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
                }
            }
            "leveling" => {
                if !ctx.has(security::LEVELING_MANAGE) {
                    return forbidden();
                }
                let before_entry = state().levels.snapshot(user_id).unwrap_or_default();
                let action_kind = str_of(&payload, "action", "set");
                let mode = str_of(&payload, "mode", "both");
                match action_kind.as_str() {
                    "resetAll" => state().levels.reset_levels(user_id),
                    "resetText" => state().levels.reset(user_id, true),
                    "resetVoice" => state().levels.reset(user_id, false),
                    "add" | "subtract" => {
                        let mut amount = i64_of(&payload, "amount", 0);
                        if action_kind == "subtract" {
                            amount = -amount;
                        }
                        if mode != "voice" {
                            state().levels.add_xp(user_id, true, amount);
                        }
                        if mode != "text" {
                            state().levels.add_xp(user_id, false, amount);
                        }
                    }
                    _ => {
                        let text_level = if has_non_null(&payload, "textLevel") {
                            i32_of(&payload, "textLevel", before_entry.text_level)
                        } else {
                            before_entry.text_level
                        };
                        let text_xp = if has_non_null(&payload, "textXp") {
                            i64_of(&payload, "textXp", before_entry.text_xp)
                        } else {
                            before_entry.text_xp
                        };
                        let voice_level = if has_non_null(&payload, "voiceLevel") {
                            i32_of(&payload, "voiceLevel", before_entry.voice_level)
                        } else {
                            before_entry.voice_level
                        };
                        let voice_xp = if has_non_null(&payload, "voiceXp") {
                            i64_of(&payload, "voiceXp", before_entry.voice_xp)
                        } else {
                            before_entry.voice_xp
                        };
                        state().levels.set_state(user_id, true, text_level, text_xp);
                        state().levels.set_state(user_id, false, voice_level, voice_xp);
                    }
                }
                state().levels.save();
                let after = state().levels.snapshot(user_id).unwrap_or_default();
                let after_json = json!({
                    "levels": levels_json(&after),
                    "levelTotals": {
                        "textXp": after.total_text(),
                        "voiceXp": after.total_voice(),
                        "xp": after.total(),
                        "textNext": crate::storage::xp_needed(after.text_level),
                        "voiceNext": crate::storage::xp_needed(after.voice_level),
                    },
                    "ranks": state().levels.rank(user_id),
                });
                audit_user_change(
                    ctx,
                    user_id,
                    "user.leveling",
                    Some(&levels_json(&before_entry)),
                    Some(&after_json),
                    reason.as_deref(),
                );
                ok(after_json)
            }
            "weekly" => {
                if !ctx.has(security::LEVELING_MANAGE) {
                    return forbidden();
                }
                let before_xp = state().weekly.xp_for(user_id);
                let action_kind = str_of(&payload, "action", "set");
                match action_kind.as_str() {
                    "reset" => state().weekly.set_xp(user_id, 0),
                    "add" | "subtract" => {
                        let amount = i64_of(&payload, "amount", 0);
                        state().weekly.adjust_xp(
                            user_id,
                            if action_kind == "subtract" { -amount } else { amount },
                        );
                    }
                    _ => {
                        let xp = if has_non_null(&payload, "xp") {
                            i64_of(&payload, "xp", before_xp)
                        } else {
                            before_xp
                        };
                        state().weekly.set_xp(user_id, xp);
                    }
                }
                let after_xp = state().weekly.xp_for(user_id);
                audit_user_change(
                    ctx,
                    user_id,
                    "user.weekly",
                    Some(&json!(before_xp)),
                    Some(&json!(after_xp)),
                    reason.as_deref(),
                );
                ok(json!({
                    "xp": after_xp,
                    "rank": state().weekly.rank_for(user_id),
                    "weekStart": state().weekly.week_start(),
                    "weekEnd": state().weekly.week_end(),
                }))
            }
            "coinflip" => {
                if !ctx.has(security::USERS_MANAGE) {
                    return forbidden();
                }
                if str_of(&payload, "action", "set") == "reset" {
                    state().coinflip.reset(user_id);
                } else {
                    state().coinflip.update(
                        user_id,
                        i64_of(&payload, "flips", 0),
                        i64_of(&payload, "guesses", 0),
                        i64_of(&payload, "wins", 0),
                        i32_of(&payload, "streak", 0),
                        i32_of(&payload, "best", 0),
                    );
                }
                let coin = state().coinflip.find(user_id);
                let after = coin.as_ref().map(|entry| serde_json::to_value(entry).unwrap_or_default());
                audit_user_change(
                    ctx,
                    user_id,
                    "user.coinflip",
                    None,
                    after.as_ref(),
                    reason.as_deref(),
                );
                ok(json!({
                    "flips": coin.as_ref().map(|entry| entry.flips).unwrap_or(0),
                    "guesses": coin.as_ref().map(|entry| entry.guesses).unwrap_or(0),
                    "wins": coin.as_ref().map(|entry| entry.wins).unwrap_or(0),
                    "streak": coin.as_ref().map(|entry| entry.streak).unwrap_or(0),
                    "best": coin.as_ref().map(|entry| entry.best).unwrap_or(0),
                    "rank": state().coinflip.rank(user_id),
                }))
            }
            "quiz" => {
                if !ctx.has(security::USERS_MANAGE) {
                    return forbidden();
                }
                if str_of(&payload, "action", "set") == "reset" {
                    state().quiz.write(|map| {
                        map.remove(user_id);
                    });
                } else {
                    let updated = crate::models::QuizStats {
                        answered: i64_of(&payload, "answered", 0),
                        points: i64_of(&payload, "points", 0),
                        streak: i32_of(&payload, "streak", 0),
                        best: i32_of(&payload, "best", 0),
                    };
                    state().quiz.write(|map| {
                        map.insert(user_id.to_string(), updated.clone());
                    });
                }
                state().quiz.save();
                let stats = state()
                    .quiz
                    .read(|map| map.get(user_id).cloned().unwrap_or_default());
                let rank = {
                    let mut list: Vec<(String, i64)> = state()
                        .quiz
                        .read(|map| map.iter().map(|(id, item)| (id.clone(), item.points)).collect());
                    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    list.iter().position(|(id, _)| id == user_id).map(|i| i + 1).unwrap_or(0)
                };
                audit_user_change(
                    ctx,
                    user_id,
                    "user.quiz",
                    None,
                    Some(&serde_json::to_value(&stats).unwrap_or_default()),
                    reason.as_deref(),
                );
                ok(json!({
                    "answered": stats.answered,
                    "points": stats.points,
                    "streak": stats.streak,
                    "best": stats.best,
                    "rank": rank,
                }))
            }
            "invites" => {
                if !ctx.has(security::USERS_MANAGE) {
                    return forbidden();
                }
                if str_of(&payload, "action", "set") == "reset" {
                    state().invites.write(|data| {
                        if let Some(entry) = data.users.get_mut(user_id) {
                            entry.bonus = 0;
                        }
                    });
                } else {
                    let bonus = i32_of(&payload, "bonus", 0);
                    state().invites.write(|data| {
                        let entry = data.users.entry(user_id.to_string()).or_default();
                        entry.bonus = bonus;
                    });
                }
                state().invites.save();
                let entry = state()
                    .invites
                    .read(|data| data.users.get(user_id).cloned().unwrap_or_default());
                let total = entry.regular + entry.bonus;
                let rank = state().invites.read(|data| {
                    data.users
                        .values()
                        .filter(|item| item.regular + item.bonus > total)
                        .count()
                        + 1
                });
                let result = json!({
                    "regular": entry.regular,
                    "leaves": entry.leaves,
                    "bonus": entry.bonus,
                    "total": total,
                    "rank": rank,
                });
                audit_user_change(
                    ctx,
                    user_id,
                    "user.invites",
                    None,
                    Some(&result),
                    reason.as_deref(),
                );
                ok(result)
            }
            "warnings" => {
                if !ctx.has(security::MODERATION_MANAGE) {
                    return forbidden();
                }
                if *method == Method::GET {
                    let warnings = state()
                        .warnings
                        .read(|map| map.get(user_id).cloned().unwrap_or_default());
                    return ok(json!({ "warnings": warnings }));
                }
                if *method == Method::DELETE {
                    let index = q_int(query, "index", -1);
                    let removed = state().warnings.write(|map| {
                        let Some(list) = map.get_mut(user_id) else {
                            return false;
                        };
                        if index < 0 || index as usize >= list.len() {
                            return false;
                        }
                        list.remove(index as usize);
                        true
                    });
                    if !removed {
                        return error(
                            StatusCode::NOT_FOUND,
                            "warning_not_found",
                            "Nie znaleziono ostrzeżenia.",
                        );
                    }
                    state().warnings.save();
                    stores::audit_record(
                        &guild_id,
                        &actor_id,
                        "user.warning.remove",
                        "moderation",
                        Some(user_id),
                        None,
                        Some(&format!("index={index}")),
                        Some("success"),
                        reason.as_deref(),
                    );
                    return ok(json!({}));
                }
                if *method != Method::POST {
                    return method_not_allowed(Some("GET, POST, DELETE"));
                }
                let reason_text = str_of(&payload, "reason", "").trim().to_string();
                if reason_text.is_empty() || reason_text.chars().count() > 500 {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_reason",
                        "Powód musi mieć 1-500 znaków.",
                    );
                }
                let count = state().warnings.write(|map| {
                    let list = map.entry(user_id.to_string()).or_default();
                    list.push(crate::models::WarningEntry {
                        moderator: actor_id.clone(),
                        reason: reason_text.clone(),
                        at: now(),
                    });
                    list.len()
                });
                state().warnings.save();
                stores::audit_record(
                    &guild_id,
                    &actor_id,
                    "user.warning.add",
                    "moderation",
                    Some(user_id),
                    None,
                    Some(&format!("count={count}")),
                    Some("success"),
                    Some(&reason_text),
                );
                let warnings = state()
                    .warnings
                    .read(|map| map.get(user_id).cloned().unwrap_or_default());
                ok(json!({ "count": count, "warnings": warnings }))
            }
            "timeout" => {
                if !ctx.has(security::MODERATION_MANAGE) {
                    return forbidden();
                }
                let Some(runtime) = crate::runtime::context() else {
                    return error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "not_ready",
                        "Bot nie jest polaczony.",
                    );
                };
                let reason_text = reason
                    .clone()
                    .unwrap_or_else(|| "Panel administracyjny".to_string());
                let (edit, timed_out, timeout_end) = match *method {
                    Method::DELETE => {
                        let edit = serenity::all::EditMember::new()
                            .enable_communication()
                            .audit_log_reason(reason_text.clone());
                        (edit, false, 0)
                    }
                    Method::POST => {
                        let minutes = clamp_i64(i64_of(&payload, "minutes", 10), 1, 40320);
                        let until_secs = now() + minutes * 60;
                        let until = match serenity::all::Timestamp::from_unix_timestamp(until_secs) {
                            Ok(value) => value,
                            Err(err) => {
                                return error(StatusCode::BAD_REQUEST, "invalid_timeout", &err.to_string());
                            }
                        };
                        let edit = serenity::all::EditMember::new()
                            .disable_communication_until(until)
                            .audit_log_reason(reason_text.clone());
                        (edit, true, until_secs)
                    }
                    _ => return method_not_allowed(Some("POST, DELETE")),
                };
                match ctx
                    .guild
                    .id
                    .edit_member(&runtime.http, member.user.id, edit)
                    .await
                {
                    Ok(_) => {
                        let timeout_detail = format!("minutes={}", i64_of(&payload, "minutes", 10));
                        stores::audit_record(
                            &guild_id,
                            &actor_id,
                            if *method == Method::DELETE {
                                "user.timeout.remove"
                            } else {
                                "user.timeout.set"
                            },
                            "moderation",
                            Some(user_id),
                            None,
                            if *method == Method::DELETE {
                                None
                            } else {
                                Some(timeout_detail.as_str())
                            },
                            Some("success"),
                            Some(&reason_text),
                        );
                        ok(json!({ "timedOut": timed_out, "timeoutEnd": timeout_end }))
                    }
                    Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
                }
            }
            "kick" => {
                if *method != Method::POST {
                    return method_not_allowed(Some("POST"));
                }
                let Some(runtime) = crate::runtime::context() else {
                    return error(StatusCode::SERVICE_UNAVAILABLE, "not_ready", "Bot nie jest polaczony.");
                };
                let reason_text = reason
                    .clone()
                    .unwrap_or_else(|| "Panel administracyjny".to_string());
                match ctx
                    .guild
                    .id
                    .kick(&runtime.http, member.user.id, Some(&reason_text))
                    .await
                {
                    Ok(_) => {
                        stores::audit_record(
                            &guild_id,
                            &actor_id,
                            "user.kick",
                            "moderation",
                            Some(user_id),
                            None,
                            None,
                            Some("success"),
                            reason.as_deref(),
                        );
                        ok(json!({}))
                    }
                    Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
                }
            }
            "ban" => {
                if *method != Method::POST {
                    return method_not_allowed(Some("POST"));
                }
                if !ctx
                    .guild
                    .member_permissions(&ctx.member)
                    .contains(serenity::all::Permissions::BAN_MEMBERS)
                {
                    return forbidden();
                }
                let Some(runtime) = crate::runtime::context() else {
                    return error(StatusCode::SERVICE_UNAVAILABLE, "not_ready", "Bot nie jest polaczony.");
                };
                let days = clamp_i64(i64_of(&payload, "deleteDays", 0), 0, 7);
                let delete_seconds = (days * 86400) as u32;
                let reason_text = reason
                    .clone()
                    .unwrap_or_else(|| "Panel administracyjny".to_string());
                match ctx
                    .guild
                    .id
                    .ban(&runtime.http, member.user.id, delete_seconds, Some(&reason_text))
                    .await
                {
                    Ok(_) => {
                        stores::audit_record(
                            &guild_id,
                            &actor_id,
                            "user.ban",
                            "moderation",
                            Some(user_id),
                            None,
                            None,
                            Some("success"),
                            reason.as_deref(),
                        );
                        ok(json!({}))
                    }
                    Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
                }
            }
            _ => error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono operacji."),
        }
    }
}

// ------------------------------------------------------------------ audit

fn audit_entry_json(ctx: &GuildContext, entry: &Value) -> Value {
    let mut item = entry.clone();
    let actor_id = str_of(entry, "actorId", "");
    if let Ok(actor_id) = actor_id.parse::<u64>()
        && let Some(member) = ctx.guild.members.get(&serenity::all::UserId::new(actor_id))
        && let Some(obj) = item.as_object_mut()
    {
        obj.insert("actorName".into(), json!(member.display_name()));
    }
    item
}

fn parse_question_snapshot(value: Option<&str>) -> Option<crate::storage::questions::Question> {
    let value = value?;
    if value.trim().is_empty() {
        return None;
    }
    let object: Value = serde_json::from_str(value).ok()?;
    let text = str_of(&object, "text", "");
    if text.trim().is_empty() {
        return None;
    }
    Some(crate::storage::questions::Question {
        id: str_of(&object, "id", ""),
        text,
        category: str_of(&object, "category", ""),
        active: !has(&object, "active") || bool_of(&object, "active", true),
        created_at: i64_of(&object, "createdAt", 0),
        updated_at: i64_of(&object, "updatedAt", 0),
        last_used_at: i64_of(&object, "lastUsedAt", 0),
        order: i32_of(&object, "order", 0),
    })
}

fn question_matches(current: &crate::storage::questions::Question, snapshot: &crate::storage::questions::Question) -> bool {
    current.text == snapshot.text
        && current.category == snapshot.category
        && current.active == snapshot.active
}

async fn revert_audit(ctx: &GuildContext, audit_id: &str) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let Some(entry) = stores::audit_find(Some(&guild_id), audit_id) else {
        return error(
            StatusCode::NOT_FOUND,
            "audit_not_found",
            "Nie znaleziono wpisu audytu.",
        );
    };
    if !entry.get("reversible").and_then(Value::as_bool).unwrap_or(false) {
        return error(
            StatusCode::BAD_REQUEST,
            "not_reversible",
            "Ta operacja nie jest odwracalna.",
        );
    }
    if entry.get("revertedAt").and_then(Value::as_i64).unwrap_or(0) > 0 {
        return error(
            StatusCode::CONFLICT,
            "already_reverted",
            "Ta zmiana została już cofnięta.",
        );
    }
    if str_of(&entry, "module", "") != "questions"
        || str_of(&entry, "entityType", "") != "question"
    {
        return error(
            StatusCode::BAD_REQUEST,
            "not_reversible",
            "Cofanie jest obecnie obsługiwane dla pytań dnia.",
        );
    }
    let target = str_of(&entry, "target", "");
    let action = str_of(&entry, "action", "");
    let old_value = entry.get("oldValue").and_then(Value::as_str);
    let new_value = entry.get("newValue").and_then(Value::as_str);
    let before = parse_question_snapshot(old_value);
    let after = parse_question_snapshot(new_value);
    
    let reverted_action = if action == "question.create" {
        let current = state().questions.read(|data| {
            data.questions.iter().find(|question| question.id == target).cloned()
        });
        let Some(current) = current else {
            return error(
                StatusCode::CONFLICT,
                "conflict",
                "Rekord został już usunięty lub zmieniony.",
            );
        };
        if let Some(after) = &after
            && !question_matches(&current, after)
        {
            return error(
                StatusCode::CONFLICT,
                "conflict",
                "Rekord został zmieniony po tej operacji. Cofnięcie przerwane.",
            );
        }
        state().questions.write(|data| {
            data.questions.retain(|question| question.id != target);
        });
        state().questions.save();
        "question.revert.create"
    } else if action == "question.update" {
        let current = state().questions.read(|data| {
            data.questions.iter().find(|question| question.id == target).cloned()
        });
        let Some(current) = current else {
            return error(
                StatusCode::CONFLICT,
                "conflict",
                "Rekord nie istnieje — nie można cofnąć edycji.",
            );
        };
        if let Some(after) = &after
            && !question_matches(&current, after)
        {
            return error(
                StatusCode::CONFLICT,
                "conflict",
                "Rekord został zmieniony po tej operacji. Cofnięcie przerwane.",
            );
        }
        let Some(before) = before else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_snapshot",
                "Brak stanu sprzed zmiany.",
            );
        };
        state().questions.write(|data| {
            if let Some(question) = data.questions.iter_mut().find(|question| question.id == target) {
                question.text = before.text.clone();
                question.category = before.category.clone();
                question.active = before.active;
                question.updated_at = now();
            }
        });
        state().questions.save();
        "question.revert.update"
    } else if action == "question.delete" {
        let exists = state().questions.read(|data| data.questions.iter().any(|question| question.id == target));
        if exists {
            return error(
                StatusCode::CONFLICT,
                "conflict",
                "Rekord o tym ID istnieje. Cofnięcie usunięcia przerwane.",
            );
        }
        let Some(before) = before else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_snapshot",
                "Brak stanu usuwanego rekordu.",
            );
        };
        state().questions.write(|data| {
            data.questions.push(crate::storage::questions::Question {
                id: target.clone(),
                text: before.text.clone(),
                category: before.category.clone(),
                active: before.active,
                created_at: before.created_at,
                updated_at: now(),
                last_used_at: before.last_used_at,
                order: before.order,
            });
            data.questions.sort_by_key(|question| question.order);
        });
        state().questions.save();
        "question.revert.delete"
    } else {
        return error(
            StatusCode::BAD_REQUEST,
            "not_reversible",
            "Nieznany typ operacji do cofnięcia.",
        );
    };
    let new_text = str_of(&entry, "newValue", "");
    let old_text = str_of(&entry, "oldValue", "");
    let revert_entry = stores::audit_record_full(
        &guild_id,
        &ctx.member_id(),
        reverted_action,
        "questions",
        Some("question"),
        Some(&target),
        if new_text.is_empty() { None } else { Some(&new_text) },
        if old_text.is_empty() { None } else { Some(&old_text) },
        Some("success"),
        Some(&format!("revertOf={audit_id}")),
        false,
    );
    stores::audit_mark_reverted(
        &guild_id,
        audit_id,
        revert_entry
            .as_ref()
            .and_then(|value| value.get("id"))
            .and_then(Value::as_str),
    );
    stores::audit_save();
    let mut result = json!({ "success": true, "reverted": audit_id });
    if let Some(revert_entry) = revert_entry
        && let Some(id) = revert_entry.get("id").and_then(Value::as_str)
    {
        result["auditId"] = json!(id);
    }
    ok(result)
}

async fn audit_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    _body: &Bytes,
) -> Response {
    if !ctx.has(security::AUDIT_VIEW) {
        return forbidden();
    }
    let id = rest.first().copied().unwrap_or("");
    let action = rest.get(1).copied().unwrap_or("");
    if *method == Method::POST && action == "revert" {
        return revert_audit(ctx, id).await;
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET"));
    }
    let guild_id = ctx.guild_id();
    if !id.trim().is_empty() {
        let Some(entry) = stores::audit_find(Some(&guild_id), id) else {
            return error(
                StatusCode::NOT_FOUND,
                "audit_not_found",
                "Nie znaleziono wpisu audytu.",
            );
        };
        return ok(audit_entry_json(ctx, &entry));
    }
    let limit = clamp_i64(q_int(query, "limit", 200), 1, 500) as usize;
    let module = q(query, "module", "").to_lowercase();
    let operation = q(query, "action", "").to_lowercase();
    let search = q(query, "query", "").to_lowercase();
    let result_filter = q(query, "status", "").to_lowercase();
    let mut items = Vec::new();
    for entry in stores::audit_list(Some(&guild_id), 500, 0) {
        if items.len() >= limit {
            break;
        }
        if !module.is_empty() && !str_of(&entry, "module", "").to_lowercase().contains(&module) {
            continue;
        }
        if !operation.is_empty() && !str_of(&entry, "action", "").to_lowercase().contains(&operation) {
            continue;
        }
        if !result_filter.is_empty()
            && str_of(&entry, "result", "").to_lowercase() != result_filter
        {
            continue;
        }
        if !search.is_empty() {
            let haystack = format!(
                "{} {} {} {} {} {} {}",
                str_of(&entry, "action", ""),
                str_of(&entry, "module", ""),
                str_of(&entry, "target", ""),
                str_of(&entry, "actorId", ""),
                str_of(&entry, "reason", ""),
                str_of(&entry, "oldValue", ""),
                str_of(&entry, "newValue", ""),
            )
            .to_lowercase();
            if !haystack.contains(&search) {
                continue;
            }
        }
        items.push(audit_entry_json(ctx, &entry));
    }
    ok(json!({ "items": items }))
}

// ------------------------------------------------------------------ alerts

fn spawn_alert_delivery(
    guild_id: String,
    alert_id: String,
    title: String,
    detail: String,
    module: String,
    priority: String,
    channel_raw: String,
) {
    tokio::spawn(async move {
        let Ok(channel_id) = channel_raw.trim().parse::<u64>() else {
            return;
        };
        let Some(runtime) = crate::runtime::context() else {
            return;
        };
        let color = match priority.as_str() {
            "critical" => 0xED4245,
            "warning" => 0xF0B232,
            _ => 0x5865F2,
        };
        let settings = crate::config_snapshot();
        let url = format!(
            "{}/alerts",
            settings.web_public_url.trim_end_matches('/')
        );
        let panel = crate::ui::Panel::new("", color)
            .text(format!("## {title}"))
            .text(detail)
            .small(format!(
                "{} · {}",
                if module.trim().is_empty() { "System" } else { &module },
                priority
            ))
            .buttons(vec![crate::ui::link_button(url, "Dashboard")]);
        let mut panel = panel;
        let files = panel.take_files();
        let message = serenity::all::CreateMessage::new()
            .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
            .components(vec![serenity::all::CreateComponent::Container(
                panel.into_container(),
            )])
            .files(files);
        if serenity::all::GenericChannelId::new(channel_id)
            .send_message(&runtime.http, message)
            .await
            .is_ok()
        {
            stores::alert_mark_delivered(&guild_id, &alert_id);
            stores::alert_save();
        }
    });
}

fn refresh_alerts(ctx: &GuildContext) {
    let guild = &ctx.guild;
    let guild_id = ctx.guild_id();
    let connected = crate::runtime::context().is_some();
    if connected {
        stores::alert_raise(
            &guild_id,
            "discord.connection",
            "info",
            "Połączenie z Discordem działa",
            "Gateway: -1 ms",
            "system",
            "discord-online",
            3600,
        );
    } else {
        stores::alert_raise(
            &guild_id,
            "discord.connection",
            "critical",
            "Bot nie jest połączony z Discordem",
            "Status: OFFLINE",
            "system",
            "discord-offline",
            300,
        );
    }
    let cached = guild.members.len();
    let total = guild.member_count.get();
    if cached < total as usize {
        stores::alert_raise(
            &guild_id,
            "cache.members",
            "warning",
            "Cache członków jest niepełny",
            &format!("{cached} / {total} członków w cache."),
            "system",
            "member-cache",
            900,
        );
    }
    let inactive: Vec<String> = crate::module_manager()
        .status()
        .into_iter()
        .filter(|(_, active)| !*active)
        .map(|(name, _)| name)
        .collect();
    if !inactive.is_empty() {
        stores::alert_raise(
            &guild_id,
            "modules.inactive",
            "warning",
            "Niektóre moduły są wyłączone",
            &inactive.join(", "),
            "modules",
            "modules-inactive",
            900,
        );
    }
    if let Ok(category_id) = ctx.settings().ticket_category.trim().parse::<u64>() {
        let category_id = serenity::all::ChannelId::new(category_id);
        let open = guild
            .viewable_channels
            .iter()
            .filter(|channel| channel.parent_id == Some(category_id))
            .count();
        if open > 0 {
            stores::alert_raise(
                &guild_id,
                "tickets.open",
                "info",
                &format!("{open} otwartych ticketów"),
                "Zgłoszenia oczekują na odpowiedź administracji.",
                "tickets",
                "tickets-open",
                900,
            );
        }
    }
    let question_settings = state().questions.read(|data| data.settings.clone());
    let active_questions = state().questions.read(|data| {
        data.questions
            .iter()
            .filter(|question| question.active && !question.text.trim().is_empty())
            .count()
    });
    if question_settings.enabled && active_questions == 0 {
        stores::alert_raise(
            &guild_id,
            "questions.empty",
            "warning",
            "Brak aktywnych pytań dnia",
            "Scheduler nie może opublikować pytania.",
            "questions",
            "questions-empty",
            1800,
        );
    }
    stores::alert_save();
    for alert in stores::alert_list(&guild_id, 100, true) {
        if alert.get("deliveredAt").and_then(Value::as_i64).unwrap_or(0) > 0 {
            continue;
        }
        let kind = str_of(&alert, "type", "");
        let Some(rule) = stores::alert_rule(&guild_id, &kind) else {
            continue;
        };
        let channel = str_of(&rule, "discordChannelId", "");
        if channel.trim().is_empty() {
            continue;
        }
        spawn_alert_delivery(
            guild_id.clone(),
            str_of(&alert, "id", ""),
            str_of(&alert, "title", ""),
            str_of(&alert, "detail", ""),
            str_of(&alert, "module", ""),
            str_of(&alert, "priority", "warning"),
            channel,
        );
    }
}

async fn alerts_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let id = rest.first().copied().unwrap_or("");
    if id == "rules" {
        if *method != Method::GET && !ctx.has(security::SYSTEM_MANAGE) {
            return forbidden();
        }
        if *method == Method::GET {
            let items: Vec<Value> = stores::alert_rules(&guild_id)
                .into_iter()
                .map(|rule| {
                    json!({
                        "type": str_of(&rule, "type", ""),
                        "priority": str_of(&rule, "priority", "warning"),
                        "enabled": bool_of(&rule, "enabled", true),
                        "cooldownSeconds": i32_of(&rule, "cooldownSeconds", 300),
                        "discordChannelId": str_of(&rule, "discordChannelId", ""),
                    })
                })
                .collect();
            return ok(json!({ "items": items }));
        }
        let payload = if *method == Method::DELETE {
            json!({})
        } else {
            match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            }
        };
        let kind = if *method == Method::DELETE {
            q(query, "type", "").to_string()
        } else {
            str_of(&payload, "type", "")
        };
        if kind.trim().is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "missing_type",
                "Brak typu alertu.",
            );
        }
        if *method == Method::DELETE {
            if !stores::alert_delete_rule(&guild_id, &kind) {
                return error(
                    StatusCode::NOT_FOUND,
                    "rule_not_found",
                    "Nie znaleziono reguły alertu.",
                );
            }
            stores::alert_save();
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "alert.rule.delete",
                "alerts",
                Some(&kind),
                None,
                None,
                Some("success"),
                None,
            );
            return ok(json!({}));
        }
        if !matches!(*method, Method::POST | Method::PATCH | Method::PUT) {
            return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
        }
        let Some(rule) = stores::alert_save_rule(
            &guild_id,
            &kind,
            &str_of(&payload, "priority", "warning"),
            !has(&payload, "enabled") || bool_of(&payload, "enabled", true),
            i32_of(&payload, "cooldownSeconds", 300),
            &str_of(&payload, "discordChannelId", ""),
        ) else {
            return error(
                StatusCode::BAD_REQUEST,
                "missing_type",
                "Brak typu alertu.",
            );
        };
        stores::alert_save();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "alert.rule.update",
            "alerts",
            Some(&kind),
            None,
            Some("updated"),
            Some("success"),
            None,
        );
        return ok(json!({
            "type": str_of(&rule, "type", ""),
            "priority": str_of(&rule, "priority", "warning"),
            "enabled": bool_of(&rule, "enabled", true),
            "cooldownSeconds": i32_of(&rule, "cooldownSeconds", 300),
            "discordChannelId": str_of(&rule, "discordChannelId", ""),
        }));
    }
    if id == "read-all" && *method == Method::POST {
        stores::alert_mark_all_read(&guild_id);
        stores::alert_save();
        return ok(json!({}));
    }
    if *method == Method::PATCH && !id.is_empty() {
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let ok_update = if has(&payload, "muteMinutes") {
            if !ctx.has(security::SYSTEM_MANAGE) {
                return forbidden();
            }
            stores::alert_mute(&guild_id, id, i32_of(&payload, "muteMinutes", 15))
        } else {
            stores::alert_mark_read(&guild_id, id)
        };
        if !ok_update {
            return error(
                StatusCode::NOT_FOUND,
                "alert_not_found",
                "Nie znaleziono alertu.",
            );
        }
        stores::alert_save();
        return ok(json!({}));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET"));
    }
    refresh_alerts(ctx);
    let limit = clamp_i64(q_int(query, "limit", 100), 1, 300) as usize;
    let include_muted = q_bool(query, "includeMuted");
    let priority = q(query, "priority", "");
    let unread_only = q_bool(query, "unread");
    let now = now();
    let mut items = Vec::new();
    let mut unread = 0usize;
    for alert in stores::alert_list(&guild_id, 300, include_muted) {
        let read_at = i64_of(&alert, "readAt", 0);
        let muted_until = i64_of(&alert, "mutedUntil", 0);
        if read_at == 0 && muted_until <= now {
            unread += 1;
        }
        if !priority.is_empty() && str_of(&alert, "priority", "") != priority {
            continue;
        }
        if unread_only && read_at > 0 {
            continue;
        }
        if items.len() >= limit {
            continue;
        }
        items.push(json!({
            "id": str_of(&alert, "id", ""),
            "type": str_of(&alert, "type", ""),
            "priority": str_of(&alert, "priority", "warning"),
            "title": str_of(&alert, "title", ""),
            "detail": str_of(&alert, "detail", ""),
            "module": str_of(&alert, "module", ""),
            "createdAt": i64_of(&alert, "createdAt", 0),
            "readAt": read_at,
            "mutedUntil": muted_until,
            "deliveredAt": i64_of(&alert, "deliveredAt", 0),
        }));
    }
    ok(json!({ "items": items, "unread": unread }))
}

// ------------------------------------------------------------------ notifications

fn notifications_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    let user_id = ctx.member_id();
    let id = rest.first().copied().unwrap_or("");
    if id.is_empty() && *method == Method::GET {
        let limit = clamp_i64(q_int(query, "limit", 50), 1, 100) as usize;
        let unread = q_bool(query, "unread");
        let level = q(query, "level", "");
        let items: Vec<Value> =
            stores::notification_list(&guild_id, &user_id, limit, unread, level)
                .iter()
                .map(stores::notification_public)
                .collect();
        return ok(json!({
            "items": items,
            "unread": stores::notification_unread(&guild_id, &user_id),
        }));
    }
    if id.is_empty() && *method == Method::POST {
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let persistent = !has(&payload, "persistent") || bool_of(&payload, "persistent", true);
        let Some(item) = stores::notification_add(
            &guild_id,
            &user_id,
            &str_of(&payload, "type", "operation"),
            &str_of(&payload, "level", "info"),
            &str_of(&payload, "title", ""),
            &str_of(&payload, "detail", ""),
            &str_of(&payload, "module", ""),
            &str_of(&payload, "target", ""),
            &str_of(&payload, "dedupeKey", ""),
            persistent,
        ) else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_notification",
                "Brak tytułu powiadomienia.",
            );
        };
        stores::notification_save();
        let mut result = stores::notification_public(&item);
        if let Some(obj) = result.as_object_mut() {
            obj.insert(
                "unread".into(),
                json!(stores::notification_unread(&guild_id, &user_id)),
            );
        }
        return json_response(StatusCode::CREATED, result);
    }
    if id == "read-all" && *method == Method::POST {
        let changed = stores::notification_mark_all_read(&guild_id, &user_id);
        stores::notification_save();
        return ok(json!({ "updated": changed, "unread": 0 }));
    }
    if id == "clear-read" && *method == Method::POST {
        let removed = stores::notification_clear_read(&guild_id, &user_id);
        stores::notification_save();
        return ok(json!({
            "removed": removed,
            "unread": stores::notification_unread(&guild_id, &user_id),
        }));
    }
    if id.is_empty() {
        return method_not_allowed(Some("GET, POST"));
    }
    if *method == Method::PATCH {
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let read = !has(&payload, "read") || bool_of(&payload, "read", true);
        if read {
            if !stores::notification_mark_read(&guild_id, &user_id, id) {
                return error(
                    StatusCode::NOT_FOUND,
                    "notification_not_found",
                    "Nie znaleziono powiadomienia.",
                );
            }
            stores::notification_save();
        }
        return ok(json!({
            "unread": stores::notification_unread(&guild_id, &user_id),
        }));
    }
    if *method == Method::DELETE {
        if !stores::notification_delete(&guild_id, &user_id, id) {
            return error(
                StatusCode::NOT_FOUND,
                "notification_not_found",
                "Nie znaleziono powiadomienia.",
            );
        }
        stores::notification_save();
        return ok(json!({
            "unread": stores::notification_unread(&guild_id, &user_id),
        }));
    }
    method_not_allowed(Some("PATCH, DELETE"))
}

// ------------------------------------------------------------------ jobs

async fn jobs_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
) -> Response {
    let guild_id = ctx.guild_id();
    let user_id = ctx.member_id();
    let id = rest.first().copied().unwrap_or("");
    if id.is_empty() && *method == Method::GET {
        let limit = clamp_i64(q_int(query, "limit", 25), 1, 100) as usize;
        return ok(json!({
            "items": stores::job_list(&guild_id, &user_id, limit),
            "running": stores::job_running(),
        }));
    }
    if id.is_empty() {
        return method_not_allowed(Some("GET"));
    }
    let sub = rest.get(1).copied().unwrap_or("");
    if sub == "cancel" && *method == Method::POST {
        if !stores::job_cancel(&guild_id, &user_id, id) {
            return error(
                StatusCode::NOT_FOUND,
                "job_not_found",
                "Nie znaleziono aktywnego zadania do anulowania.",
            );
        }
        stores::audit_record(
            &guild_id,
            &user_id,
            "job.cancel",
            "jobs",
            Some(id),
            None,
            None,
            Some("success"),
            None,
        );
        return ok(json!({}));
    }
    let Some(raw) = stores::job_find_raw(&guild_id, &user_id, id) else {
        return error(
            StatusCode::NOT_FOUND,
            "job_not_found",
            "Nie znaleziono zadania.",
        );
    };
    if sub == "download" && *method == Method::GET {
        let status = str_of(&raw, "status", "");
        let result_file = str_of(&raw, "resultFile", "");
        if result_file.trim().is_empty() || status != "succeeded" {
            return error(
                StatusCode::CONFLICT,
                "job_not_ready",
                "Wynik zadania nie jest gotowy.",
            );
        }
        let Some(path) = stores::job_result_file_path(&result_file) else {
            return error(
                StatusCode::NOT_FOUND,
                "result_missing",
                "Plik wyniku nie istnieje.",
            );
        };
        let read_path = path.clone();
        let data = match web_blocking(move || std::fs::read(&read_path)).await {
            Ok(Ok(data)) => data,
            Ok(Err(_)) => {
                return error(
                    StatusCode::NOT_FOUND,
                    "result_missing",
                    "Plik wyniku nie istnieje.",
                );
            }
            Err(resp) => return resp,
        };
        let content_type = if result_file.ends_with(".csv") {
            "text/csv; charset=utf-8"
        } else {
            "application/octet-stream"
        };
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("result.bin");
        return common::bytes_response(
            StatusCode::OK,
            content_type,
            data,
            &[(
                "Content-Disposition",
                format!("attachment; filename=\"{filename}\""),
            )],
        );
    }
    if *method == Method::GET {
        return ok(stores::job_public_json(&raw));
    }
    method_not_allowed(Some("GET"))
}

// ------------------------------------------------------------------ giveaways / polls / suggestions

async fn giveaways_resource(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    if *method == Method::POST {
        if !ctx.has(security::GIVEAWAYS_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let action = str_of(&payload, "action", "");
        if action == "create" {
            let channel_id = str_of(&payload, "channelId", "");
            let prize = str_of(&payload, "prize", "").trim().to_string();
            let mut end_unix = i64_of(&payload, "endUnix", 0);
            if end_unix <= 0 && has(&payload, "minutes") {
                end_unix = now() + i64_of(&payload, "minutes", 1).max(1) * 60;
            }
            if channel_id.trim().is_empty()
                || prize.is_empty()
                || prize.chars().count() > 200
                || end_unix <= now()
            {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_giveaway",
                    "Podaj kanał, nagrodę i czas zakończenia w przyszłości.",
                );
            }
            let Ok(channel_raw) = channel_id.parse::<u64>() else {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_giveaway",
                    "Podaj kanał, nagrodę i czas zakończenia w przyszłości.",
                );
            };
            let Some(runtime) = crate::runtime::context() else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "discord_error",
                    "Nie udało się opublikować losowania na Discordzie.",
                );
            };
            let organizer = format!("<@{}>", ctx.member_id());
            let giveaway = crate::models::GiveawayStored {
                channel_id: channel_id.clone(),
                prize: prize.clone(),
                organizer: organizer.clone(),
                end_unix,
                participants: Vec::new(),
            };
            let panel = crate::ui::brand("Losowanie")
                .text("Kliknij przycisk poniżej, aby wziąć udział.")
                .field("Nagroda", crate::ui::trim(&prize, 200))
                .field("Uczestnicy", "`0`")
                .field("Organizator", &organizer)
                .field("Koniec", format!("<t:{end_unix}:R> · <t:{end_unix}:f>"))
                .footer()
                .buttons(vec![crate::ui::button(
                    "giveaway_join",
                    "Weź udział (0)",
                    serenity::all::ButtonStyle::Primary,
                )]);
            let mut panel = panel;
            let files = panel.take_files();
            let message = serenity::all::CreateMessage::new()
                .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
                .components(vec![serenity::all::CreateComponent::Container(
                    panel.into_container(),
                )])
                .files(files);
            let sent = match serenity::all::GenericChannelId::new(channel_raw)
                .send_message(&runtime.http, message)
                .await
            {
                Ok(sent) => sent,
                Err(_) => {
                    return error(
                        StatusCode::BAD_GATEWAY,
                        "discord_error",
                        "Nie udało się opublikować losowania na Discordzie.",
                    );
                }
            };
            let id = sent.id.get().to_string();
            state().giveaways.write(|map| {
                map.insert(id.clone(), giveaway);
            });
            state().giveaways.save();
            let http = runtime.http.clone();
            let id_clone = id.clone();
            let delay = (end_unix - now()).max(0) as u64;
            tokio::spawn(async move {
                if delay > 0 {
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                }
                crate::commands::giveaway::end_giveaway(&http, &id_clone).await;
            });
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "giveaway.create",
                "giveaways",
                Some(&id),
                None,
                Some(&format!("prize={prize}, end={end_unix}")),
                Some("success"),
                None,
            );
            return json_response(StatusCode::CREATED, json!({ "id": id }));
        }
        if action == "finish" {
            let id = str_of(&payload, "id", "");
            let Some(runtime) = crate::runtime::context() else {
                return error(
                    StatusCode::NOT_FOUND,
                    "giveaway_not_found",
                    "Nie znaleziono aktywnego losowania.",
                );
            };
            if !crate::commands::giveaway::end_giveaway(&runtime.http, &id).await {
                return error(
                    StatusCode::NOT_FOUND,
                    "giveaway_not_found",
                    "Nie znaleziono aktywnego losowania.",
                );
            }
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "giveaway.finish",
                "giveaways",
                Some(&id),
                None,
                None,
                Some("success"),
                None,
            );
            return ok(json!({}));
        }
        if action == "reroll" {
            let id = str_of(&payload, "id", "");
            let Some(runtime) = crate::runtime::context() else {
                return error(
                    StatusCode::BAD_REQUEST,
                    "reroll_unavailable",
                    "Nie można ponownie losować: brak historii lub uczestników.",
                );
            };
            let Some(winner) = crate::commands::giveaway::reroll_giveaway(&runtime.http, &id).await else {
                return error(
                    StatusCode::BAD_REQUEST,
                    "reroll_unavailable",
                    "Nie można ponownie losować: brak historii lub uczestników.",
                );
            };
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "giveaway.reroll",
                "giveaways",
                Some(&id),
                None,
                Some(&winner),
                Some("success"),
                None,
            );
            return ok(json!({ "winner": winner }));
        }
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_action",
            "Nieznana operacja giveaway.",
        );
    }
    if *method == Method::PATCH || *method == Method::DELETE {
        if !ctx.has(security::GIVEAWAYS_MANAGE) {
            return forbidden();
        }
        if *method == Method::DELETE {
            let id = q(query, "id", "");
            if !crate::commands::giveaway::cancel_giveaway(id) {
                return error(
                    StatusCode::NOT_FOUND,
                    "giveaway_not_found",
                    "Nie znaleziono losowania.",
                );
            }
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "giveaway.cancel",
                "giveaways",
                Some(id),
                None,
                None,
                Some("success"),
                None,
            );
            return ok(json!({}));
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let id = str_of(&payload, "id", "");
        let prize = str_of(&payload, "prize", "").trim().to_string();
        let end_unix = i64_of(&payload, "endUnix", 0);
        if prize.is_empty() || prize.chars().count() > 200 || end_unix <= now() {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_giveaway",
                "Nieprawidłowe dane losowania.",
            );
        }
        let updated = state().giveaways.write(|map| {
            let Some(giveaway) = map.get_mut(&id) else {
                return false;
            };
            giveaway.prize = prize.clone();
            giveaway.end_unix = end_unix;
            true
        });
        if !updated {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_giveaway",
                "Nieprawidłowe dane losowania.",
            );
        }
        state().giveaways.save();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "giveaway.update",
            "giveaways",
            Some(&id),
            None,
            Some(&format!("prize={prize}, end={end_unix}")),
            Some("success"),
            None,
        );
        return ok(json!({}));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
    }
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let items: Vec<Value> = state().giveaways.read(|map| {
        map.iter()
            .filter(|(_, item)| guild_channel(&ctx.guild, &item.channel_id).is_some())
            .map(|(id, item)| {
                json!({
                    "id": id,
                    "channelId": item.channel_id,
                    "prize": item.prize,
                    "organizer": item.organizer,
                    "endUnix": item.end_unix,
                    "participants": item.participants.len(),
                    "participantIds": item.participants,
                })
            })
            .collect()
    });
    let history: Vec<Value> = state().giveaway_history.read(|map| {
        map.values()
            .map(|item| serde_json::to_value(item).unwrap_or_default())
            .collect()
    });
    ok(json!({ "items": items, "history": history }))
}

fn poll_json(id: &str, poll: &crate::models::PollStored, author_name: Option<&str>) -> Value {
    let mut value = json!({
        "id": id,
        "question": poll.question,
        "options": poll.options,
        "votes": poll.votes,
        "author": poll.author,
        "createdAt": poll.created_at,
    });
    if let Some(name) = author_name
        && let Some(obj) = value.as_object_mut()
    {
        obj.insert("authorName".into(), json!(name));
    }
    value
}

fn polls_resource(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    if *method == Method::DELETE {
        if !ctx.has(security::POLLS_MANAGE) {
            return forbidden();
        }
        let id = q(query, "id", "");
        let removed = state().polls.write(|map| map.remove(id).is_some());
        if !removed {
            return error(
                StatusCode::NOT_FOUND,
                "poll_not_found",
                "Nie znaleziono ankiety.",
            );
        }
        state().polls.save();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "poll.delete",
            "polls",
            Some(id),
            None,
            None,
            Some("success"),
            None,
        );
        return ok(json!({}));
    }
    if *method == Method::POST || *method == Method::PATCH {
        if !ctx.has(security::POLLS_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if *method == Method::POST {
            let question = str_of(&payload, "question", "").trim().to_string();
            let mut options: Vec<String> = Vec::new();
            if let Some(list) = payload.get("options").and_then(Value::as_array) {
                for item in list {
                    let text = string_value(item).unwrap_or_default().trim().to_string();
                    if !text.is_empty() {
                        options.push(text);
                    }
                }
            } else if let Some(raw) = payload.get("options").and_then(Value::as_str) {
                options = raw
                    .split(',')
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                    .collect();
            }
            if question.is_empty() || options.len() < 2 || options.len() > 10 {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_poll",
                    "Podaj pytanie i od 2 do 10 opcji.",
                );
            }
            let mut raw_poll_id = chrono::Utc::now().timestamp_millis();
            let id = loop {
                let candidate = raw_poll_id.to_string();
                if !state().polls.read(|map| map.contains_key(&candidate)) {
                    break candidate;
                }
                raw_poll_id = raw_poll_id.saturating_add(1);
            };
            let votes = vec![Vec::new(); options.len()];
            let poll = crate::models::PollStored {
                question,
                options,
                votes,
                author: format!("<@{}>", ctx.member_id()),
                created_at: chrono::Utc::now().timestamp_millis(),
            };
            state().polls.write(|map| {
                map.insert(id.clone(), poll.clone());
            });
            state().polls.save();
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "poll.create",
                "polls",
                Some(&id),
                None,
                Some(&poll.question),
                Some("success"),
                None,
            );
            return json_response(
                StatusCode::CREATED,
                json!({ "id": id, "poll": poll_json(&id, &poll, None) }),
            );
        }
        let id = str_of(&payload, "id", "");
        let updated_poll = state().polls.write(|map| {
            let poll = map.get_mut(&id)?;
            if has_non_null(&payload, "question") {
                let question = str_of(&payload, "question", &poll.question).trim().to_string();
                if question.is_empty() {
                    return None;
                }
                poll.question = question;
            }
            if let Some(list) = payload.get("options").and_then(Value::as_array) {
                let options: Vec<String> = list
                    .iter()
                    .filter_map(string_value)
                    .map(|text| text.trim().to_string())
                    .filter(|text| !text.is_empty())
                    .collect();
                if options.len() < 2 || options.len() > 10 {
                    return None;
                }
                poll.options = options;
                poll.votes.resize_with(poll.options.len(), Vec::new);
            }
            Some(poll.clone())
        });
        let Some(poll) = updated_poll else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_poll",
                "Nieprawidłowe dane ankiety.",
            );
        };
        state().polls.save();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "poll.update",
            "polls",
            Some(&id),
            None,
            Some(&poll.question),
            Some("success"),
            None,
        );
        return ok(json!({ "ok": true, "poll": poll_json(&id, &poll, None) }));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
    }
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let items: Vec<Value> = state().polls.read(|map| {
        map.iter()
            .filter_map(|(id, poll)| {
                let author_id: String = poll.author.chars().filter(|ch| ch.is_ascii_digit()).collect();
                let author_name = if author_id.is_empty() {
                    None
                } else {
                    let member = author_id
                        .parse::<u64>()
                        .ok()
                        .and_then(|raw| ctx.guild.members.get(&serenity::all::UserId::new(raw)));
                    let member = member?;
                    Some(member.display_name().to_string())
                };
                Some(poll_json(id, poll, author_name.as_deref()))
            })
            .collect()
    });
    ok(json!({ "items": items, "polls": items.clone() }))
}

fn suggestion_json(id: &str, suggestion: &crate::models::Suggestion, author_name: Option<&str>) -> Value {
    let mut value = json!({
        "id": id,
        "author": suggestion.author,
        "content": suggestion.content,
        "status": suggestion.status,
        "timestamp": suggestion.timestamp,
        "upvotes": suggestion.upvotes,
        "downvotes": suggestion.downvotes,
    });
    if let Some(name) = author_name
        && let Some(obj) = value.as_object_mut()
    {
        obj.insert("authorName".into(), json!(name));
    }
    value
}

fn suggestions_resource(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    if *method == Method::POST {
        if !ctx.has(security::SUGGESTIONS_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let content = str_of(&payload, "content", "").trim().to_string();
        if content.is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_suggestion",
                "Nieprawidłowe dane sugestii.",
            );
        }
        let id: String = uuid::Uuid::new_v4().to_string().chars().take(8).collect();
        let suggestion = crate::models::Suggestion {
            author: str_of(&payload, "author", &ctx.member_id()),
            content,
            status: str_of(&payload, "status", "open"),
            timestamp: now(),
            upvotes: std::collections::HashSet::new(),
            downvotes: std::collections::HashSet::new(),
        };
        state().suggestions.write(|map| {
            map.insert(id.clone(), suggestion.clone());
        });
        state().suggestions.mark_dirty();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "suggestion.create",
            "suggestions",
            Some(&id),
            None,
            Some(&suggestion.content),
            Some("success"),
            None,
        );
        return json_response(
            StatusCode::CREATED,
            json!({ "id": id, "suggestion": suggestion_json(&id, &suggestion, None) }),
        );
    }
    if *method == Method::PATCH || *method == Method::DELETE {
        if !ctx.has(security::SUGGESTIONS_MANAGE) {
            return forbidden();
        }
        if *method == Method::DELETE {
            let id = q(query, "id", "");
            let removed = state().suggestions.write(|map| map.remove(id).is_some());
            if !removed {
                return error(
                    StatusCode::NOT_FOUND,
                    "suggestion_not_found",
                    "Nie znaleziono sugestii.",
                );
            }
            state().suggestions.save();
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "suggestion.delete",
                "suggestions",
                Some(id),
                None,
                None,
                Some("success"),
                None,
            );
            return ok(json!({}));
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let id = str_of(&payload, "id", "");
        let status = str_of(&payload, "status", "");
        let content = str_of(&payload, "content", "");
        let updated = state().suggestions.write(|map| {
            let Some(suggestion) = map.get_mut(&id) else {
                return false;
            };
            if !status.trim().is_empty() {
                suggestion.status = status.clone();
            }
            if !content.trim().is_empty() {
                suggestion.content = content.clone();
            }
            true
        });
        if !updated {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_suggestion",
                "Nieprawidłowe dane sugestii.",
            );
        }
        state().suggestions.save();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "suggestion.update",
            "suggestions",
            Some(&id),
            None,
            Some(&format!("status={status}")),
            Some("success"),
            None,
        );
        return ok(json!({}));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
    }
    if !ctx.has(security::DASHBOARD_VIEW) {
        return forbidden();
    }
    let items: Vec<Value> = state().suggestions.read(|map| {
        map.iter()
            .filter_map(|(id, suggestion)| {
                let author_id = suggestion.author.trim();
                let author_name = if author_id.is_empty() {
                    None
                } else {
                    let member = author_id
                        .parse::<u64>()
                        .ok()
                        .and_then(|raw| ctx.guild.members.get(&serenity::all::UserId::new(raw)))?;
                    Some(member.display_name().to_string())
                };
                Some(suggestion_json(id, suggestion, author_name.as_deref()))
            })
            .collect()
    });
    ok(json!({ "items": items, "suggestions": items.clone() }))
}

// ------------------------------------------------------------------ tickets

async fn tickets_resource(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    if *method == Method::PATCH || *method == Method::DELETE {
        if !ctx.has(security::TICKETS_MANAGE) {
            return forbidden();
        }
        let payload = if *method == Method::DELETE {
            json!({})
        } else {
            match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            }
        };
        let id = if *method == Method::DELETE {
            q(query, "id", "").to_string()
        } else {
            str_of(&payload, "id", "")
        };
        let Some(channel) = guild_channel(&ctx.guild, &id).cloned() else {
            return error(
                StatusCode::NOT_FOUND,
                "ticket_not_found",
                "Nie znaleziono zgłoszenia.",
            );
        };
        if *method == Method::DELETE {
            let Some(runtime) = crate::runtime::context() else {
                return error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "not_ready",
                    "Bot nie jest polaczony.",
                );
            };
            match runtime.http.delete_channel(channel.id.widen(), Some("Panel administracyjny")).await
            {
                Ok(_) => {
                    stores::audit_record(
                        &guild_id,
                        &ctx.member_id(),
                        "ticket.close",
                        "tickets",
                        Some(&id),
                        Some(channel.base.name.as_ref()),
                        None,
                        Some("success"),
                        None,
                    );
                    return ok(json!({}));
                }
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
                }
            }
        }
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "not_ready",
                "Bot nie jest polaczony.",
            );
        };
        let mut edit = serenity::all::EditChannel::new();
        if has_non_null(&payload, "name") {
            edit = edit.name(str_of(&payload, "name", channel.base.name.as_ref()));
        }
        if has_non_null(&payload, "topic") {
            edit = edit.topic(str_of(&payload, "topic", ""));
        }
        if has_non_null(&payload, "slowmode")
            && let Some(value) = non_max_u16(i64_of(&payload, "slowmode", 0), 0, 21600)
        {
            edit = edit.rate_limit_per_user(value);
        }
        match channel.id.edit(&runtime.http, edit).await {
            Ok(updated) => {
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    "ticket.update",
                    "tickets",
                    Some(&id),
                    None,
                    Some(updated.base.name.as_ref()),
                    Some("success"),
                    None,
                );
                ok(channel_json(&ctx.guild, &updated))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
        }
    } else if *method == Method::GET {
        if !ctx.has(security::TICKETS_VIEW) {
            return forbidden();
        }
        let mut items = Vec::new();
        if let Ok(category_id) = ctx.settings().ticket_category.trim().parse::<u64>() {
            let category_id = serenity::all::ChannelId::new(category_id);
            for channel in ctx.guild.viewable_channels.iter() {
                if channel.parent_id != Some(category_id) {
                    continue;
                }
                if !matches!(
                    channel.base.kind,
                    serenity::all::ChannelType::Text | serenity::all::ChannelType::News
                ) {
                    continue;
                }
                let mut item = channel_json(&ctx.guild, channel);
                if let Some(obj) = item.as_object_mut() {
                    obj.insert(
                        "created".into(),
                        json!(channel.id.created_at().unix_timestamp()),
                    );
                }
                items.push(item);
            }
        }
        let open = items.len();
        ok(json!({ "open": open, "items": items, "tickets": items.clone() }))
    } else {
        method_not_allowed(Some("GET, PATCH, DELETE"))
    }
}

// ------------------------------------------------------------------ logs / message logs

async fn guild_logs(ctx: &GuildContext, query: &HashMap<String, String>) -> Response {
    if !ctx.has(security::AUDIT_VIEW) {
        return forbidden();
    }
    let limit = clamp_i64(q_int(query, "limit", 50), 1, 100) as u8;
    let settings = ctx.settings();
    let channel_id = if !settings.mod_log_channel.trim().is_empty() {
        settings.mod_log_channel.clone()
    } else {
        settings.log_channel.clone()
    };
    let mut items = Vec::new();
    let mut log_error: Option<String> = None;
    let mut configured = false;
    if let Some(runtime) = crate::runtime::context()
        && let Ok(raw) = channel_id.trim().parse::<u64>()
    {
        let channel_id_obj = serenity::all::ChannelId::new(raw);
        configured = ctx.guild.viewable_channels.get(&channel_id_obj).is_some();
        let channel = serenity::all::GenericChannelId::new(raw);
        match channel
            .messages(&runtime.http, serenity::all::GetMessages::new().limit(limit))
            .await
        {
            Ok(messages) => {
                for message in messages {
                    let author = message
                        .member
                        .as_ref()
                        .and_then(|member| member.nick.as_ref().map(|nick| nick.to_string()))
                        .unwrap_or_else(|| message.author.display_name().to_string());
                    items.push(json!({
                        "id": message.id.get().to_string(),
                        "authorId": message.author.id.get().to_string(),
                        "author": author,
                        "avatar": message.author.avatar_url().unwrap_or_else(|| message.author.default_avatar_url()),
                        "timestamp": message.timestamp.unix_timestamp(),
                        "content": message.content.to_string(),
                        "attachments": message.attachments.len(),
                        "jumpUrl": format!("https://discord.com/channels/{}/{}/{}", ctx.guild_id(), channel_id, message.id),
                    }));
                }
            }
            Err(err) => {
                log_error = Some(err.to_string());
            }
        }
    }
    let mut result = json!({
        "channelId": channel_id,
        "configured": configured,
        "items": items,
    });
    if let Some(error) = log_error
        && let Some(obj) = result.as_object_mut()
    {
        obj.insert("error".into(), json!(error));
    }
    ok(result)
}

fn message_log_stats(guild_id: &str) -> Value {
    crate::logs::service().stats(guild_id)
}

fn epoch_date_millis(value: &str, end: bool) -> i64 {
    if value.trim().is_empty() {
        return 0;
    }
    if let Ok(number) = value.trim().parse::<i64>() {
        return number * 1000;
    }
    let Ok(date) = chrono::NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d") else {
        return 0;
    };
    let date = if end {
        date + chrono::Duration::days(1)
    } else {
        date
    };
    let Some(naive) = date.and_hms_opt(0, 0, 0) else {
        return 0;
    };
    use chrono::TimeZone;
    chrono_tz::Europe::Warsaw
        .from_local_datetime(&naive)
        .single()
        .map(|value| value.timestamp_millis())
        .unwrap_or(0)
}

fn log_csv(value: &str) -> String {
    csv_quote(value)
}

fn log_attachment_json(guild_id: &str, message_id: &str, attachment: &crate::logs::AttachmentSnapshot) -> Value {
    json!({
        "id": attachment.attachment_id,
        "name": attachment.file_name,
        "contentType": attachment.content_type,
        "size": attachment.size,
        "width": attachment.width,
        "height": attachment.height,
        "spoiler": attachment.spoiler,
        "status": attachment.status,
        "error": attachment.error,
        "sha256": attachment.sha256,
        "url": format!("/api/v1/guilds/{guild_id}/message-logs/{message_id}/attachments/{}", attachment.attachment_id),
    })
}

async fn web_blocking<T: Send + 'static>(
    task: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Response> {
    tokio::task::spawn_blocking(task).await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "Operacja nie powiodla sie.",
        )
    })
}

async fn message_logs_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
) -> Response {
    let archive_role = ctx
        .member
        .roles
        .iter()
        .any(|role| ctx.settings().message_log_archive_roles.contains(&role.get().to_string()));
    if !ctx.has(security::AUDIT_VIEW)
        && !ctx.has(security::MODERATION_VIEW)
        && !archive_role
    {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let id = rest.first().copied().unwrap_or("");
    if id == "stats" {
        let gid = guild_id.clone();
        let stats = match web_blocking(move || crate::logs::service().stats(&gid)).await {
            Ok(stats) => stats,
            Err(resp) => return resp,
        };
        return ok(stats);
    }
    if id == "export" {
        let format = q(query, "format", "json").to_lowercase();
        let gid = guild_id.clone();
        let search = query.get("q").cloned();
        let user = query.get("user").cloned();
        let channel = query.get("channel").cloned();
        let kind = query.get("type").cloned();
        let from = epoch_date_millis(q(query, "from", ""), false);
        let to = epoch_date_millis(q(query, "to", ""), true);
        let attachments = q_bool(query, "attachments");
        let export = match web_blocking(move || -> Result<(String, &'static str, &'static str), String> {
            let rows = crate::logs::service().list_events(
                &gid,
                search.as_deref(),
                user.as_deref(),
                channel.as_deref(),
                kind.as_deref(),
                from,
                to,
                attachments,
                1,
                5000,
            )?;
            if format == "csv" {
                let mut out = String::from(
                    "id,authorId,author,channelId,content,createdAt,deletedAt,attachments\n",
                );
                for row in rows {
                    out.push_str(&format!(
                        "{},{},{},{},{},{},{},{}\n",
                        log_csv(&row.message_id),
                        log_csv(&row.author_id),
                        log_csv(&row.author_name),
                        log_csv(&row.channel_id),
                        log_csv(&row.content),
                        row.created_at,
                        row.deleted_at,
                        row.attachments
                    ));
                }
                Ok((out, "text/csv; charset=utf-8", "csv"))
            } else {
                let items: Vec<Value> = rows
                    .into_iter()
                    .map(|row| {
                        json!({
                            "id": row.message_id,
                            "authorId": row.author_id,
                            "author": row.author_name,
                            "channelId": row.channel_id,
                            "content": row.content,
                            "createdAt": row.created_at,
                            "deletedAt": row.deleted_at,
                            "attachments": row.attachments,
                        })
                    })
                    .collect();
                Ok((
                    json_to_string(&Value::Array(items)),
                    "application/json; charset=utf-8",
                    "json",
                ))
            }
        })
        .await
        {
            Ok(Ok(export)) => export,
            Ok(Err(err)) => {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &err);
            }
            Err(resp) => return resp,
        };
        let (body, content_type, extension) = export;
        return common::bytes_response(
            StatusCode::OK,
            content_type,
            body.into_bytes(),
            &[
                (
                    "Content-Disposition",
                    format!("attachment; filename=\"message-logs.{extension}\""),
                ),
                ("X-Content-Type-Options", "nosniff".to_string()),
            ],
        );
    }
    if *method == Method::DELETE && !id.is_empty() {
        if !ctx.has(security::CONFIG_MANAGE) {
            return forbidden();
        }
        let gid = guild_id.clone();
        let message_id = id.to_string();
        match web_blocking(move || crate::logs::service().purge(&gid, &message_id)).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &err);
            }
            Err(resp) => return resp,
        }
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "message-log.purge",
            "message-logs",
            Some(id),
            None,
            None,
            Some("success"),
            None,
        );
        return ok(json!({}));
    }
    if rest.len() >= 3 && rest.get(1) == Some(&"attachments") {
        let attachment_id = rest[2].to_string();
        let gid = guild_id.clone();
        let message_id = id.to_string();
        let data_dir = state().data_dir.clone();
        let result = web_blocking(move || -> Result<(Vec<u8>, String, String), &'static str> {
            let database = crate::logs::service().database_arc();
            let row = database
                .find_attachment(&gid, &attachment_id)
                .map_err(|_| "internal")?;
            let Some(row) = row.filter(|row| {
                row.message_id == message_id && !row.attachment.storage_path.trim().is_empty()
            }) else {
                return Err("not_found");
            };
            let root = data_dir.join("message-logs");
            let root = std::fs::canonicalize(&root).map_err(|_| "not_found")?;
            let path = std::path::Path::new(&row.attachment.storage_path);
            let path = std::fs::canonicalize(path).map_err(|_| "not_found")?;
            if !path.starts_with(&root) || !path.is_file() {
                return Err("not_found");
            }
            let bytes = std::fs::read(&path).map_err(|_| "not_found")?;
            let content_type = if row.attachment.content_type.trim().is_empty() {
                "application/octet-stream".to_string()
            } else {
                row.attachment.content_type.trim().to_string()
            };
            Ok((bytes, content_type, safe_download_name(&row.attachment.file_name)))
        })
        .await;
        let (bytes, content_type, filename) = match result {
            Ok(Ok(data)) => data,
            Ok(Err("not_found")) => {
                return error(
                    StatusCode::NOT_FOUND,
                    "attachment_not_found",
                    "Nie znaleziono zalacznika.",
                );
            }
            Ok(Err(_)) => {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "Blad bazy.");
            }
            Err(resp) => return resp,
        };
        return common::bytes_response(
            StatusCode::OK,
            &content_type,
            bytes,
            &[
                (
                    "Content-Disposition",
                    format!("inline; filename=\"{filename}\""),
                ),
                ("X-Content-Type-Options", "nosniff".to_string()),
                ("Cache-Control", "private, max-age=60".to_string()),
            ],
        );
    }
    if rest.len() >= 2 && rest.get(1) == Some(&"transcript") {
        let format = q(query, "format", "txt").to_string();
        let gid = guild_id.clone();
        let message_id = id.to_string();
        let safe_format = match format.to_lowercase().as_str() {
            "txt" | "json" => format.to_lowercase(),
            _ => "html".to_string(),
        };
        let transcript = {
            let format_for_task = format.clone();
            web_blocking(move || {
                crate::logs::service().message_transcript(&gid, &message_id, &format_for_task)
            })
            .await
        };
        match transcript {
            Ok(Ok(Some(bytes))) => {
                let safe = safe_format;
                let content_type = match safe.as_str() {
                    "json" => "application/json; charset=utf-8",
                    "html" => "text/html; charset=utf-8",
                    _ => "text/plain; charset=utf-8",
                };
                return common::bytes_response(
                    StatusCode::OK,
                    content_type,
                    bytes,
                    &[(
                        "Content-Disposition",
                        format!("attachment; filename=\"transcript-{id}.{safe}\""),
                    )],
                );
            }
            Ok(Ok(None)) => {
                return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono wpisu.");
            }
            Ok(Err(err)) => {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &err);
            }
            Err(resp) => return resp,
        }
    }
    if !id.is_empty() {
        let gid = guild_id.clone();
        let message_id = id.to_string();
        let details = match web_blocking(move || {
            crate::logs::service().message_details(&gid, &message_id)
        })
        .await
        {
            Ok(Ok(Some(details))) => details,
            Ok(Ok(None)) => {
                return error(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "Nie znaleziono wpisu archiwum.",
                );
            }
            Ok(Err(err)) => {
                return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &err);
            }
            Err(resp) => return resp,
        };
        let mut result = crate::logs::log_entry_json(&details.stored, &guild_id);
        if let Some(obj) = result.as_object_mut() {
            let versions: Vec<Value> = details
                .versions
                .iter()
                .map(|version| {
                    json!({
                        "version": version.version,
                        "content": version.content,
                        "editedAt": version.edited_at,
                    })
                })
                .collect();
            obj.insert("versions".into(), Value::Array(versions));
            let attachments: Vec<Value> = details
                .attachments
                .iter()
                .map(|row| log_attachment_json(&guild_id, id, &row.attachment))
                .collect();
            obj.insert("attachments".into(), Value::Array(attachments));
        }
        return ok(result);
    }
    let page = q_int(query, "page", 1).max(1) as i32;
    let limit = clamp_i64(q_int(query, "limit", 25), 1, 100) as i32;
    let from = epoch_date_millis(q(query, "from", ""), false);
    let to = epoch_date_millis(q(query, "to", ""), true);
    let attachments_only = q_bool(query, "attachments");
    let gid = guild_id.clone();
    let search = query.get("q").cloned();
    let user = query.get("user").cloned();
    let channel = query.get("channel").cloned();
    let kind = query.get("type").cloned();
    let result = match web_blocking(move || -> Result<(Vec<Value>, i64, Value), String> {
        let service = crate::logs::service();
        let rows = service.list_events(
            &gid,
            search.as_deref(),
            user.as_deref(),
            channel.as_deref(),
            kind.as_deref(),
            from,
            to,
            attachments_only,
            page,
            limit,
        )?;
        let total = service
            .count_events(
                &gid,
                search.as_deref(),
                user.as_deref(),
                channel.as_deref(),
                kind.as_deref(),
                from,
                to,
                attachments_only,
            )
            .unwrap_or(rows.len() as i64);
        let items: Vec<Value> = rows
            .into_iter()
            .map(|row| {
                json!({
                    "id": row.message_id,
                    "channelId": row.channel_id,
                    "authorId": row.author_id,
                    "author": row.author_name,
                    "avatar": row.author_avatar,
                    "content": row.content,
                    "createdAt": row.created_at,
                    "editedAt": row.edited_at,
                    "deletedAt": row.deleted_at,
                    "deletedBy": row.deleted_by,
                    "attachments": row.attachments,
                    "editCount": row.edit_count,
                })
            })
            .collect();
        let stats = service.stats(&gid);
        Ok((items, total, stats))
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &err);
        }
        Err(resp) => return resp,
    };
    let (items, total, stats) = result;
    ok(json!({
        "items": items,
        "page": page,
        "limit": limit,
        "total": total,
        "pages": ((total + limit as i64 - 1) / limit as i64).max(1),
        "stats": stats,
    }))
}

// ------------------------------------------------------------------ permissions / admin suite

async fn permissions_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::PERMISSIONS_VIEW) {
        return forbidden();
    }
    let sub = rest.first().copied().unwrap_or("");
    if sub == "effective" {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let user_id = q(query, "userId", "");
        let channel_id = q(query, "channelId", "");
        let member = user_id
            .parse::<u64>()
            .ok()
            .and_then(|raw| ctx.guild.members.get(&serenity::all::UserId::new(raw)))
            .cloned();
        let channel_raw = channel_id.parse::<u64>().ok();
        let channel = channel_raw.and_then(|raw| guild_channel(&ctx.guild, &raw.to_string()).cloned());
        let (Some(member), Some(channel)) = (member, channel) else {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono użytkownika lub kanału.",
            );
        };
        let permissions = security::effective_permissions(&ctx.guild, &member, channel.id);
        return ok(json!({
            "userId": member.user.id.get().to_string(),
            "userName": member.display_name(),
            "channelId": channel.id.get().to_string(),
            "channelName": channel.base.name.to_string(),
            "permissions": permissions,
        }));
    }
    if *method == Method::POST && sub == "fix" {
        if !ctx.has(security::PERMISSIONS_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if str_of(&payload, "confirm", "") != "CONFIRM" {
            return error(
                StatusCode::BAD_REQUEST,
                "confirmation_required",
                "Operacja wymaga potwierdzenia CONFIRM.",
            );
        }
        let role_id = str_of(&payload, "roleId", "");
        let role = role_id
            .parse::<u64>()
            .ok()
            .and_then(|raw| ctx.guild.roles.get(&serenity::all::RoleId::new(raw)).cloned());
        let Some(role) = role else {
            return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono roli.");
        };
        if !security::can_manage_role(&ctx.guild, &ctx.member, &role) {
            return error(
                StatusCode::FORBIDDEN,
                "forbidden",
                "Brak możliwości zarządzania tą rolą.",
            );
        }
        let old_raw = role.permissions.bits() as i64;
        let mut updated = role.permissions;
        updated.remove(serenity::all::Permissions::ADMINISTRATOR);
        let new_raw = updated.bits() as i64;
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "not_ready",
                "Bot nie jest polaczony.",
            );
        };
        let edit = serenity::all::EditRole::new().permissions(updated);
        match ctx.guild.id.edit_role(&runtime.http, role.id, edit).await {
            Ok(_) => {
                stores::audit_record_full(
                    &ctx.guild_id(),
                    &ctx.member_id(),
                    "permissions.remove_administrator",
                    "permissions",
                    Some("role"),
                    Some(&role.id.get().to_string()),
                    Some(&old_raw.to_string()),
                    Some(&new_raw.to_string()),
                    Some("success"),
                    None,
                    true,
                );
                ok(json!({
                    "ok": true,
                    "roleId": role.id.get().to_string(),
                    "previousRaw": old_raw,
                }))
            }
            Err(err) => {
                stores::audit_record_full(
                    &ctx.guild_id(),
                    &ctx.member_id(),
                    "permissions.remove_administrator",
                    "permissions",
                    Some("role"),
                    Some(&role.id.get().to_string()),
                    Some(&old_raw.to_string()),
                    None,
                    Some("failed"),
                    Some(&err.to_string()),
                    false,
                );
                error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string())
            }
        }
    } else {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        ok(json!({ "risks": security::inspect_risks(&ctx.guild) }))
    }
}

fn errors_list() -> Vec<Value> {
    state().errors.read(|data| data.errors.clone())
}

async fn admin_suite_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::DIAGNOSTICS_VIEW) {
        return forbidden();
    }
    let sub = rest.first().copied().unwrap_or("");
    if sub == "tasks" {
        if *method == Method::POST && rest.get(2) == Some(&"run") {
            if !ctx.has(security::DIAGNOSTICS_MANAGE) {
                return forbidden();
            }
            let name = rest.get(1).copied().unwrap_or("");
            let target = match name {
                "save" | "flush" => "save_all",
                other => other,
            };
            let started = std::time::Instant::now();
            return match crate::systems::scheduler::trigger(target).await {
                Ok(result) => {
                    stores::audit_record(
                        &ctx.guild_id(),
                        &ctx.member_id(),
                        "scheduler.run",
                        "scheduler",
                        Some(target),
                        None,
                        Some(&format!("{} ms", started.elapsed().as_millis())),
                        Some("success"),
                        Some("Ręczne uruchomienie zadania scheduler"),
                    );
                    ok(result)
                }
                Err(message) => {
                    stores::audit_record(
                        &ctx.guild_id(),
                        &ctx.member_id(),
                        "scheduler.run",
                        "scheduler",
                        Some(target),
                        None,
                        None,
                        Some("failed"),
                        Some(&message),
                    );
                    error(StatusCode::BAD_REQUEST, "task_error", &message)
                }
            };
        }
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        return ok(crate::systems::scheduler::list());
    }
    if sub == "modules" && *method == Method::POST && rest.get(2) == Some(&"restart") {
        if !ctx.has(security::DIAGNOSTICS_MANAGE) {
            return forbidden();
        }
        let name = rest.get(1).copied().unwrap_or("");
        let restarted = crate::module_manager().restart(name).await;
        stores::audit_record(
            &ctx.guild_id(),
            &ctx.member_id(),
            "module.restart",
            "modules",
            Some(name),
            None,
            Some(if restarted { "ok" } else { "failed" }),
            Some(if restarted { "success" } else { "failed" }),
            Some("Restart modułu z dashboardu"),
        );
        return ok(json!({ "ok": restarted }));
    }
    if sub == "modules"
        && *method == Method::POST
        && matches!(rest.get(2), Some(&"enable") | Some(&"disable"))
    {
        if !ctx.has(security::DIAGNOSTICS_MANAGE) {
            return forbidden();
        }
        let name = rest.get(1).copied().unwrap_or("");
        let enabled = rest.get(2) == Some(&"enable");
        let before = crate::module_manager()
            .health()
            .into_iter()
            .find(|module| module.name.eq_ignore_ascii_case(name))
            .map(|module| serde_json::to_value(module.state).unwrap_or_else(|_| json!("UNKNOWN")));
        return match crate::module_manager()
            .set_enabled(name, enabled, &ctx.member_id())
            .await
        {
            Ok((_, state)) => {
                stores::audit_record(
                    &ctx.guild_id(),
                    &ctx.member_id(),
                    if enabled { "module.enable" } else { "module.disable" },
                    "modules",
                    Some(name),
                    before.as_ref().map(|value| value.to_string()).as_deref(),
                    Some(&format!("{state:?}")),
                    Some("success"),
                    Some("Zmiana stanu modułu z dashboardu"),
                );
                ok(json!({
                    "ok": true,
                    "name": name,
                    "enabled": enabled,
                    "state": serde_json::to_value(state).unwrap_or_else(|_| json!("UNKNOWN")),
                }))
            }
            Err(err) => error(StatusCode::NOT_FOUND, "module_not_found", &err),
        };
    }
    if sub == "database" {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        return ok(crate::storage::integrity::report());
    }
    if sub == "errors" {
        if *method == Method::POST && rest.len() >= 2 {
            if !ctx.has(security::DIAGNOSTICS_MANAGE) {
                return forbidden();
            }
            let id = rest[1];
            state().errors.write(|data| {
                for item in data.errors.iter_mut() {
                    if item.get("id").and_then(Value::as_str) == Some(id)
                        && let Some(obj) = item.as_object_mut() {
                            obj.insert("status".into(), json!("resolved"));
                            obj.insert("resolvedAt".into(), json!(now()));
                        }
                }
            });
            state().errors.save();
            return ok(json!({}));
        }
        let items: Vec<Value> = errors_list()
            .into_iter()
            .map(|item| {
                json!({
                    "id": str_of(&item, "id", ""),
                    "module": str_of(&item, "module", ""),
                    "type": str_of(&item, "type", ""),
                    "message": str_of(&item, "message", ""),
                    "stack": str_of(&item, "stack", ""),
                    "status": str_of(&item, "status", "open"),
                    "severity": str_of(&item, "severity", "error"),
                    "firstSeen": i64_of(&item, "firstSeen", 0),
                    "lastSeen": i64_of(&item, "lastSeen", 0),
                    "count": i64_of(&item, "count", 1),
                })
            })
            .collect();
        return ok(json!({ "items": items }));
    }
    let modules: Vec<Value> = crate::module_manager()
        .health()
        .into_iter()
        .map(|module| {
            json!({
                "name": module.name,
                "status": serde_json::to_value(module.state).unwrap_or_else(|_| json!("ERROR")),
                "startedAt": module.started_at,
                "stoppedAt": module.stopped_at,
                "lastError": module.last_error,
                "errorCount": module.error_count,
                "startupMillis": module.startup_millis,
                "restartable": module.restartable,
                "dependencies": module.dependencies,
                "dependencyStates": module.dependency_states,
                "enabled": module.enabled,
                "description": module.description,
                "category": module.category,
                "configIssues": module.config_issues,
                "missingPermissions": module.missing_permissions,
                "lastHealthCheckAt": module.last_health_check_at,
            })
        })
        .collect();
    let open_errors = errors_list()
        .iter()
        .filter(|item| str_of(item, "status", "open") != "resolved")
        .count();
    let data_folder = state().data_dir.clone();
    let processors = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1);
    let process = crate::utils::sysinfo::stats();
    let runtime = crate::metrics::runtime_snapshot();
    ok(json!({
        "uptimeMs": process_uptime_ms(),
        "heapUsed": process.memory_used,
        "heapMax": process.memory_total,
        "nonHeapUsed": 0,
        "memoryUsed": process.memory_used,
        "memoryMax": process.memory_total,
        "cpuPercent": (process.cpu_percent * 10.0).round() / 10.0,
        "threads": if process.threads > 0 { process.threads } else { runtime.get("workers").and_then(Value::as_u64).unwrap_or(1) },
        "processors": processors,
        "loadAverage": 0.0,
        "gcTimeMs": 0,
        "gcCount": 0,
        "diskFree": 0,
        "diskTotal": 0,
        "jdaStatus": jda_status(),
        "runtimeStatus": jda_status(),
        "runtimeVersion": "Serenity (Rust)",
        "language": "Rust",
        "gatewayPing": crate::metrics::gateway_ping_ms(),
        "runtime": runtime,
        "process": crate::metrics::process_snapshot(),
        "metrics": crate::metrics::snapshot(),
        "modules": modules,
        "events": {},
        "openErrors": open_errors,
        "messageLogs": message_log_stats(&ctx.guild_id()),
        "performance": {
            "latency": crate::metrics::snapshot().get("latency").cloned().unwrap_or_else(|| json!({})),
            "tasks": crate::systems::scheduler::summary(),
            "schedulerActive": crate::systems::scheduler::summary().get("running").and_then(Value::as_u64).unwrap_or(0),
            "schedulerClosed": crate::systems::scheduler::summary().get("total").and_then(Value::as_u64).unwrap_or(0),
            "cache": {
                "anilist": crate::utils::anilist::status(),
                "images": crate::utils::images::status(),
                "renderPending": crate::metrics::render_pending(),
                "renderActive": crate::metrics::render_active(),
            },
        },
        "dataFolder": data_folder.display().to_string(),
        "_": body.len(),
    }))
}

// ------------------------------------------------------------------ workflows / custom commands

fn workflows_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::WORKFLOWS_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let id = rest.first().copied().unwrap_or("");
    if id == "executions" {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let items: Vec<Value> = crate::events::workflows::executions(None, 100)
            .into_iter()
            .filter_map(|execution| serde_json::to_value(execution).ok())
            .collect();
        return ok(json!({ "items": items }));
    }
    if !id.is_empty() && rest.get(1) == Some(&"executions") {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let items: Vec<Value> = crate::events::workflows::executions(Some(id), 100)
            .into_iter()
            .filter_map(|execution| serde_json::to_value(execution).ok())
            .collect();
        return ok(json!({ "items": items }));
    }
    if *method == Method::POST && !id.is_empty() && rest.get(1) == Some(&"test") {
        if !ctx.has(security::WORKFLOWS_MANAGE) {
            return forbidden();
        }
        let Some(workflow) = crate::events::workflows::find_workflow(id) else {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        };
        if workflow.guild_id != guild_id {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let user_id = str_of(&payload, "userId", "");
        let channel_id = str_of(&payload, "channelId", "");
        let content = str_of(&payload, "content", "");
        return ok(crate::events::workflows::test_workflow(
            &workflow,
            &guild_id,
            &user_id,
            &channel_id,
            &content,
        ));
    }
    if *method == Method::POST && !id.is_empty() && rest.get(1) == Some(&"run") {
        if !ctx.has(security::WORKFLOWS_MANAGE) {
            return forbidden();
        }
        let Some(workflow) = crate::events::workflows::find_workflow(id) else {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        };
        if workflow.guild_id != guild_id {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        }
        if !crate::events::workflows::run_now(id, &guild_id, &ctx.member_id()) {
            return error(
                StatusCode::CONFLICT,
                "not_running",
                "Automatyzacja jest wyłączona lub bot nie jest połączony.",
            );
        }
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "workflow.run",
            "workflows",
            Some("workflow"),
            Some(id),
            None,
            None,
            Some("success"),
            None,
            false,
        );
        return ok(json!({ "ok": true }));
    }
    if *method == Method::DELETE && !id.is_empty() {
        if !ctx.has(security::WORKFLOWS_MANAGE) {
            return forbidden();
        }
        let Some(existing) = crate::events::workflows::find_workflow(id) else {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        };
        if existing.guild_id != guild_id {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        }
        crate::events::workflows::delete_workflow(id);
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "workflow.delete",
            "workflows",
            Some("workflow"),
            Some(id),
            None,
            None,
            Some("success"),
            None,
            false,
        );
        return ok(json!({}));
    }
    if *method == Method::POST || *method == Method::PATCH {
        if !ctx.has(security::WORKFLOWS_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if !payload.is_object() {
            return error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON.");
        }
        let mut workflow: crate::models::Workflow = match serde_json::from_value(payload) {
            Ok(workflow) => workflow,
            Err(_) => {
                return error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON.");
            }
        };
        if !workflow.id.trim().is_empty()
            && let Some(existing) = crate::events::workflows::find_workflow(&workflow.id)
            && existing.guild_id != guild_id
        {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Nie znaleziono automatyzacji.",
            );
        }
        workflow.guild_id = guild_id.clone();
        let saved = crate::events::workflows::save_workflow(workflow);
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "workflow.save",
            "workflows",
            Some("workflow"),
            Some(&saved.id),
            None,
            Some(&saved.name),
            Some("success"),
            None,
            false,
        );
        return ok(serde_json::to_value(&saved).unwrap_or_default());
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
    }
    let items: Vec<Value> = crate::events::workflows::list_workflows(Some(&guild_id))
        .into_iter()
        .filter_map(|workflow| serde_json::to_value(workflow).ok())
        .collect();
    ok(json!({ "items": items }))
}

async fn custom_commands_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::COMMANDS_MANAGE) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let id = rest.first().copied().unwrap_or("");
    if *method == Method::DELETE && !id.is_empty() {
        crate::events::custom_commands::delete_command(&guild_id, id);
        if let Some(runtime) = crate::runtime::context() {
            crate::events::custom_commands::sync_guild_id_string(runtime, &guild_id).await;
        }
        return ok(json!({}));
    }
    if *method == Method::POST || *method == Method::PATCH {
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        if !payload.is_object() {
            return error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON.");
        }
        let mut command: crate::models::CustomCommand = match serde_json::from_value(payload.clone()) {
            Ok(command) => command,
            Err(_) => {
                return error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON.");
            }
        };
        let existing = if command.id.trim().is_empty() {
            None
        } else {
            Some(crate::events::custom_commands::find_command(
                Some(&guild_id),
                &command.id,
            ))
        };
        if command.id.trim().is_empty() {
            command.enabled = true;
        } else {
            let Some(found) = existing.flatten() else {
                return error(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "Nie znaleziono komendy.",
                );
            };
            if !has(&payload, "enabled") {
                command.enabled = found.enabled;
            }
        }
        command.guild_id = guild_id.clone();
        match crate::events::custom_commands::save_command(command) {
            Ok(saved) => {
                if let Some(runtime) = crate::runtime::context() {
                    crate::events::custom_commands::sync_guild_id_string(runtime, &guild_id).await;
                }
                stores::audit_record_full(
                    &guild_id,
                    &ctx.member_id(),
                    "custom-command.save",
                    "commands",
                    Some("command"),
                    Some(&saved.id),
                    None,
                    Some(&saved.name),
                    Some("success"),
                    None,
                    false,
                );
                ok(serde_json::to_value(&saved).unwrap_or_default())
            }
            Err(err) => error(StatusCode::BAD_REQUEST, "validation_error", &err),
        }
    } else if *method == Method::GET {
        let items: Vec<Value> = crate::events::custom_commands::list_commands(Some(&guild_id))
            .into_iter()
            .filter_map(|command| serde_json::to_value(command).ok())
            .collect();
        ok(json!({ "items": items.clone(), "commands": items }))
    } else {
        method_not_allowed(Some("GET, POST, PATCH, DELETE"))
    }
}
// ------------------------------------------------------------------ server backups / automod / misc

async fn server_backups_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    let id = rest.first().copied().unwrap_or("");
    if id == "settings" {
        if !ctx.has(security::BACKUPS_VIEW) {
            return forbidden();
        }
        if *method == Method::PATCH {
            if !ctx.has(security::BACKUPS_CREATE) {
                return forbidden();
            }
            let payload = match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            };
            let current = crate::systems::backups::settings();
            let updated = crate::systems::backups::update_settings(crate::models::BackupSettings {
                enabled: if has_non_null(&payload, "enabled") { bool_of(&payload, "enabled", current.enabled) } else { current.enabled },
                frequency: str_of(&payload, "frequency", &current.frequency),
                hour: i32_of(&payload, "hour", current.hour),
                minute: i32_of(&payload, "minute", current.minute),
                retention: i32_of(&payload, "retention", current.retention),
                max_backups: i32_of(&payload, "maxBackups", current.max_backups),
            });
            return ok(serde_json::to_value(updated).unwrap_or_default());
        }
        if *method != Method::GET {
            return method_not_allowed(Some("GET, PATCH"));
        }
        return ok(serde_json::to_value(crate::systems::backups::settings()).unwrap_or_default());
    }
    if id.is_empty() {
        if *method == Method::POST {
            if !ctx.has(security::BACKUPS_CREATE) {
                return forbidden();
            }
            let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
            let label = str_of(&payload, "label", "");
            match crate::systems::backups::create_backup_string(&guild_id, &label, &ctx.member_id(), false).await {
                Ok(backup) => {
                    let backup_id = backup.id.clone();
                    let backup_label = backup.label.clone();
                    stores::audit_record_full(
                        &guild_id,
                        &ctx.member_id(),
                        "server-backup.create",
                        "backups",
                        Some("backup"),
                        Some(&backup_id),
                        None,
                        Some(&backup_label),
                        Some("success"),
                        None,
                        false,
                    );
                    return ok(serde_json::to_value(backup).unwrap_or_default());
                }
                Err(err) => {
                    return error(StatusCode::INTERNAL_SERVER_ERROR, "backup_failed", &err);
                }
            }
        }
        if *method != Method::GET {
            return method_not_allowed(Some("GET, POST"));
        }
        if !ctx.has(security::BACKUPS_VIEW) {
            return forbidden();
        }
        let items: Vec<Value> = crate::systems::backups::list()
            .into_iter()
            .filter(|backup| backup.guild_id == guild_id)
            .filter_map(|backup| serde_json::to_value(backup).ok())
            .collect();
        return ok(json!({ "items": items, "settings": serde_json::to_value(crate::systems::backups::settings()).unwrap_or_default() }));
    }
    if id == "jobs" {
        if !ctx.has(security::BACKUPS_VIEW) {
            return forbidden();
        }
        if let Some(job_id) = rest.get(1).copied().filter(|value| !value.is_empty()) {
            let Some(job) = crate::systems::backups::job(job_id) else {
                return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono zadania.");
            };
            if job.guild_id != guild_id {
                return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono zadania.");
            }
            return ok(serde_json::to_value(job).unwrap_or_default());
        }
        return ok(json!({ "items": crate::systems::backups::jobs(Some(&guild_id)).into_iter().filter_map(|job| serde_json::to_value(job).ok()).collect::<Vec<_>>() }));
    }
    let backup = crate::systems::backups::find(id)
        .filter(|backup| backup.guild_id == guild_id);
    if backup.is_none() {
        return error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono kopii.");
    }
    if *method == Method::DELETE {
        if !ctx.has(security::BACKUPS_CREATE) {
            return forbidden();
        }
        crate::systems::backups::delete(id);
        return ok(json!({}));
    }
    if rest.get(1) == Some(&"plan") {
        if !ctx.has(security::BACKUPS_VIEW) {
            return forbidden();
        }
        return match crate::systems::backups::plan_restore_string(id, &guild_id).await {
            Ok(operations) => ok(json!({
                "operations": operations.into_iter().filter_map(|operation| serde_json::to_value(operation).ok()).collect::<Vec<_>>()
            })),
            Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, "backup_failed", &err),
        };
    }
    if *method == Method::POST
        && rest.len() >= 3
        && rest.get(1) == Some(&"restore")
        && rest.get(2) == Some(&"async")
    {
        if !ctx.has(security::BACKUPS_RESTORE) {
            return forbidden();
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        if str_of(&payload, "confirm", "") != "CONFIRM" {
            return error(
                StatusCode::BAD_REQUEST,
                "confirmation_required",
                "Operacja wymaga potwierdzenia CONFIRM.",
            );
        }
        let restore_data = bool_of(&payload, "restoreData", false);
        let job = crate::systems::backups::restore_async(id, &guild_id, restore_data, &ctx.member_id()).await;
        let job_id = job.id.clone();
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "server-backup.restore-async",
            "backups",
            Some("backup"),
            Some(id),
            None,
            Some(&job_id),
            Some("success"),
            None,
            false,
        );
        return ok(serde_json::to_value(job).unwrap_or_default());
    }
    if *method == Method::POST && rest.get(1) == Some(&"restore") {
        if !ctx.has(security::BACKUPS_RESTORE) {
            return forbidden();
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        if str_of(&payload, "confirm", "") != "CONFIRM" {
            return error(
                StatusCode::BAD_REQUEST,
                "confirmation_required",
                "Operacja wymaga potwierdzenia CONFIRM.",
            );
        }
        let restore_data = bool_of(&payload, "restoreData", false);
        let result = crate::systems::backups::restore(
            id,
            &guild_id,
            restore_data,
            true,
            &ctx.member_id(),
        )
        .await;
        let ok_result = result.ok;
        let error_text = result.errors.join("; ");
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "server-backup.restore",
            "backups",
            Some("backup"),
            Some(id),
            None,
            None,
            Some(if ok_result { "success" } else { "partial" }),
            if error_text.is_empty() { None } else { Some(&error_text) },
            false,
        );
        let body_result = json!({
            "ok": ok_result,
            "completed": result.completed,
            "errors": result.errors,
        });
        return ok(body_result);
    }
    if !ctx.has(security::BACKUPS_VIEW) {
        return forbidden();
    }
    match crate::systems::backups::detail(id) {
        Ok(Some(payload)) => ok(payload),
        Ok(None) => error(StatusCode::NOT_FOUND, "not_found", "Nie znaleziono kopii."),
        Err(err) => error(StatusCode::INTERNAL_SERVER_ERROR, "backup_failed", &err),
    }
}

fn automod_resource(ctx: &GuildContext, method: &Method, body: &Bytes) -> Response {
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    if *method == Method::PATCH {
        if !ctx.has(security::SYSTEM_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let parsed: crate::models::AutoModState = match serde_json::from_value(payload) {
            Ok(state_value) => state_value,
            Err(_) => {
                return error(StatusCode::BAD_REQUEST, "invalid_json", "Nieprawidłowy JSON.");
            }
        };
        state().automod.write(|stored| *stored = parsed);
        state().automod.save();
        stores::audit_record_full(
            &ctx.guild_id(),
            &ctx.member_id(),
            "automod.update",
            "automod",
            Some("settings"),
            Some("settings"),
            None,
            None,
            Some("success"),
            None,
            false,
        );
        return ok(state()
            .automod
            .read(|stored| serde_json::to_value(stored).unwrap_or_default()));
    }
    if *method != Method::GET {
        return method_not_allowed(Some("GET, PATCH"));
    }
    ok(state()
        .automod
        .read(|stored| serde_json::to_value(stored).unwrap_or_default()))
}

fn welcome_api(ctx: &GuildContext) -> Response {
    if !ctx.has(security::CONFIG_VIEW) {
        return forbidden();
    }
    let settings = ctx.settings();
    let insert_channel = |result: &mut Map<String, Value>, key: &str, id: &str| {
        result.insert(key.to_string(), json!(id));
        let name = guild_channel(&ctx.guild, id).map(|channel| channel.base.name.to_string());
        result.insert(
            format!("{key}Name"),
            name.map(Value::String).unwrap_or(Value::Null),
        );
    };
    let insert_role = |result: &mut Map<String, Value>, key: &str, id: &str| {
        result.insert(key.to_string(), json!(id));
        let name = id
            .parse::<u64>()
            .ok()
            .and_then(|raw| ctx.guild.roles.get(&serenity::all::RoleId::new(raw)))
            .map(|role| role.name.to_string());
        result.insert(
            format!("{key}Name"),
            name.map(Value::String).unwrap_or(Value::Null),
        );
    };
    let mut result = Map::new();
    insert_channel(&mut result, "welcomeChannel", &settings.welcome_channel);
    insert_channel(&mut result, "rulesChannel", &settings.rules_channel);
    insert_channel(&mut result, "voiceCounter", &settings.voice_counter);
    insert_role(&mut result, "autoRole", &settings.auto_role);
    insert_role(&mut result, "verifyRole", &settings.verify_role);
    result.insert("memberJoinActive".into(), json!(true));
    result.insert(
        "memberEvents".into(),
        serde_json::to_value(state().member_events.summary(&ctx.guild_id())).unwrap_or_default(),
    );
    ok(Value::Object(result))
}

async fn moderation_api(ctx: &GuildContext, rest: &[&str]) -> Response {
    if !ctx.has(security::MODERATION_VIEW) {
        return forbidden();
    }
    if let Some(user_id) = rest.first().copied().filter(|value| !value.is_empty()) {
        if !valid_id(user_id) {
            return error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "Nie znaleziono użytkownika na serwerze.",
            );
        }
        if resolve_target_member(ctx, user_id).await.is_none() {
            return error(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "Nie znaleziono użytkownika na serwerze.",
            );
        }
        let warnings = state()
            .warnings
            .read(|map| map.get(user_id).cloned().unwrap_or_default());
        return ok(json!({
            "userId": user_id,
            "warnings": warnings,
        }));
    }
    ok(json!({}))
}

async fn tempvoice_resource(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    if *method == Method::GET {
        let items: Vec<Value> = state().temp_voice.read(|list| {
            list.iter()
                .filter_map(|raw| {
                    let channel = ctx
                        .guild
                        .viewable_channels
                        .get(&serenity::all::ChannelId::new(*raw as u64))?;
                    if channel.base.kind != serenity::all::ChannelType::Voice {
                        return None;
                    }
                    Some(channel_json(&ctx.guild, channel))
                })
                .collect()
        });
        return ok(json!({
            "hubChannelId": ctx.settings().voice_hub,
            "items": items,
            "channels": items,
        }));
    }
    if !ctx.has(security::SYSTEM_MANAGE) {
        return forbidden();
    }
    let payload = if *method == Method::DELETE {
        json!({})
    } else {
        match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        }
    };
    let id = if *method == Method::DELETE {
        q(query, "id", "").to_string()
    } else {
        str_of(&payload, "id", "")
    };
    let Some(channel) = guild_channel(&ctx.guild, &id)
        .filter(|channel| channel.base.kind == serenity::all::ChannelType::Voice)
        .cloned()
    else {
        return error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            "Nie znaleziono kanału tymczasowego.",
        );
    };
    let Some(runtime) = crate::runtime::context() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "not_ready",
            "Bot nie jest polaczony.",
        );
    };
    if *method == Method::DELETE {
        match runtime.http.delete_channel(channel.id.widen(), Some("Panel administracyjny")).await
        {
            Ok(_) => {
                let raw = channel.id.get() as i64;
                state().temp_voice.write(|list| list.retain(|value| *value != raw));
                state().temp_voice.save();
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    "tempvoice.delete",
                    "tempvoice",
                    Some(&id),
                    Some(channel.base.name.as_ref()),
                    None,
                    Some("success"),
                    None,
                );
                ok(json!({}))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
        }
    } else if *method == Method::PATCH {
        let mut edit = serenity::all::EditChannel::new();
        if has_non_null(&payload, "name") {
            edit = edit.name(str_of(&payload, "name", channel.base.name.as_ref()));
        }
        if has_non_null(&payload, "limit")
            && let Some(value) = non_max_u16(i64_of(&payload, "limit", 0), 0, 99)
        {
            edit = edit.user_limit(value);
        }
        match channel.id.edit(&runtime.http, edit).await {
            Ok(updated) => {
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    "tempvoice.update",
                    "tempvoice",
                    Some(&id),
                    Some(channel.base.name.as_ref()),
                    Some(updated.base.name.as_ref()),
                    Some("success"),
                    None,
                );
                ok(channel_json(&ctx.guild, &updated))
            }
            Err(err) => error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string()),
        }
    } else {
        method_not_allowed(Some("GET, PATCH, DELETE"))
    }
}

// ------------------------------------------------------------------ questions

fn effective_question_channel(settings: &crate::storage::questions::QuestionSettings) -> String {
    if settings.channel_id.trim().is_empty() {
        crate::config_snapshot().question_channel
    } else {
        settings.channel_id.clone()
    }
}

fn effective_question_hour(settings: &crate::storage::questions::QuestionSettings) -> i32 {
    if (0..=23).contains(&settings.hour) {
        settings.hour
    } else if settings.hour < 0 {
        crate::config_snapshot().question_hour
    } else {
        settings.hour
    }
}

fn effective_question_minute(settings: &crate::storage::questions::QuestionSettings) -> i32 {
    if (0..=59).contains(&settings.minute) {
        settings.minute
    } else if settings.minute < 0 {
        crate::config_snapshot().question_minute
    } else {
        settings.minute
    }
}

fn effective_question_timezone(settings: &crate::storage::questions::QuestionSettings) -> String {
    if settings.timezone.trim().is_empty() {
        "Europe/Warsaw".to_string()
    } else {
        settings.timezone.clone()
    }
}

fn question_json(question: &crate::storage::questions::Question) -> Value {
    json!({
        "id": question.id,
        "text": question.text,
        "category": question.category,
        "active": question.active,
        "createdAt": question.created_at,
        "updatedAt": question.updated_at,
        "lastUsedAt": question.last_used_at,
        "order": question.order,
        "used": question.last_used_at > 0,
    })
}

fn question_snapshot_json(question: &crate::storage::questions::Question) -> String {
    json_to_string(&json!({
        "id": question.id,
        "text": question.text,
        "category": question.category,
        "active": question.active,
        "order": question.order,
        "createdAt": question.created_at,
        "updatedAt": question.updated_at,
        "lastUsedAt": question.last_used_at,
    }))
}

fn question_settings_json() -> Value {
    let settings = state().questions.read(|data| data.settings.clone());
    let remaining = state().questions.read(|data| {
        data.questions
            .iter()
            .filter(|question| question.active && !question.text.trim().is_empty())
            .count()
    });
    json!({
        "enabled": settings.enabled,
        "channelId": settings.channel_id,
        "effectiveChannelId": effective_question_channel(&settings),
        "hour": effective_question_hour(&settings),
        "minute": effective_question_minute(&settings),
        "timezone": effective_question_timezone(&settings),
        "selectionMode": settings.selection_mode,
        "avoidRepeats": settings.avoid_repeats,
        "lastPublishedDate": settings.last_published_date,
        "lastPublishedId": settings.last_published_id,
        "lastPublishedAt": settings.last_published_at,
        "lastMessageId": settings.last_message_id,
        "remaining": remaining,
    })
}

fn question_validation_error(message: &str) -> Response {
    let lower = message.to_lowercase();
    if lower.contains("istnieje") {
        error(StatusCode::CONFLICT, "duplicate_question", message)
    } else {
        error(StatusCode::BAD_REQUEST, "invalid_question", message)
    }
}

fn questions_list(query: &HashMap<String, String>) -> Response {
    let search = q(query, "query", "").trim().to_lowercase();
    let status = q(query, "status", "all");
    let sort = q(query, "sort", "order");
    let page = q_int(query, "page", 1).max(1) as usize;
    let limit = clamp_i64(q_int(query, "limit", 50), 1, 200) as usize;
    let all = state().questions.read(|data| data.questions.clone());
    let mut filtered: Vec<crate::storage::questions::Question> = all
        .iter()
        .filter(|question| match status {
            "active" => question.active,
            "inactive" => !question.active,
            _ => true,
        })
        .filter(|question| {
            search.is_empty()
                || question.text.to_lowercase().contains(&search)
                || question.category.to_lowercase().contains(&search)
        })
        .cloned()
        .collect();
    match sort {
        "text" => filtered.sort_by(|a, b| {
            a.text
                .to_lowercase()
                .cmp(&b.text.to_lowercase())
        }),
        "created" => filtered.sort_by_key(|a| std::cmp::Reverse(a.created_at)),
        "lastUsed" => filtered.sort_by_key(|a| std::cmp::Reverse(a.last_used_at)),
        _ => filtered.sort_by_key(|question| question.order),
    }
    let total = filtered.len();
    let from = ((page - 1) * limit).min(total);
    let to = (from + limit).min(total);
    let items: Vec<Value> = filtered[from..to].iter().map(question_json).collect();
    let active = all.iter().filter(|question| question.active).count();
    let used = all.iter().filter(|question| question.last_used_at > 0).count();
    let remaining = all
        .iter()
        .filter(|question| question.active && !question.text.trim().is_empty())
        .count();
    ok(json!({
        "page": page,
        "limit": limit,
        "total": total,
        "items": items,
        "counts": {
            "total": all.len(),
            "active": active,
            "inactive": all.len() - active,
            "used": used,
            "remaining": remaining,
        },
        "settings": question_settings_json(),
    }))
}

fn questions_export(query: &HashMap<String, String>) -> Response {
    let format = q(query, "format", "json").to_lowercase();
    let extension = if format == "txt" { "txt" } else { "json" };
    let filename = format!(
        "pookie-questions-{}.{extension}",
        chrono::Local::now().format("%Y-%m-%d")
    );
    let questions = state().questions.read(|data| data.questions.clone());
    if format == "txt" {
        let mut text = String::new();
        for question in questions {
            text.push_str(&question.text);
            text.push('\n');
        }
        return common::bytes_response(
            StatusCode::OK,
            "text/plain; charset=utf-8",
            text.into_bytes(),
            &[(
                "Content-Disposition",
                format!("attachment; filename=\"{filename}\""),
            )],
        );
    }
    let items: Vec<Value> = questions
        .iter()
        .map(|question| {
            json!({
                "text": question.text,
                "category": question.category,
                "active": question.active,
                "order": question.order,
            })
        })
        .collect();
    let body = json_to_string(&json!({
        "version": 2,
        "exportedAt": chrono::Utc::now().to_rfc3339(),
        "items": items,
    }));
    common::bytes_response(
        StatusCode::OK,
        "application/json; charset=utf-8",
        body.into_bytes(),
        &[(
            "Content-Disposition",
            format!("attachment; filename=\"{filename}\""),
        )],
    )
}

fn questions_history() -> Response {
    let items: Vec<Value> = state().questions.read(|data| {
        data.publications
            .iter()
            .map(|publication| {
                json!({
                    "questionId": publication.question_id,
                    "questionText": publication.question_text,
                    "messageId": publication.message_id,
                    "channelId": publication.channel_id,
                    "at": publication.at,
                    "scheduled": publication.scheduled,
                })
            })
            .collect()
    });
    ok(json!({ "items": items }))
}

fn questions_duplicates() -> Response {
    let questions = state().questions.read(|data| data.questions.clone());
    let mut seen: HashMap<String, usize> = HashMap::new();
    for question in &questions {
        let key = question.text.trim().to_lowercase();
        *seen.entry(key).or_insert(0) += 1;
    }
    let items: Vec<Value> = questions
        .iter()
        .filter(|question| {
            seen.get(&question.text.trim().to_lowercase()).copied().unwrap_or(0) > 1
        })
        .map(question_json)
        .collect();
    ok(json!({ "count": items.len(), "items": items }))
}

fn questions_settings(ctx: &GuildContext, body: &Bytes) -> Response {
    if !ctx.has(security::CONFIG_MANAGE) {
        return forbidden();
    }
    let payload = match parse_body_object(body) {
        Ok(value) => value,
        Err(resp) => return resp,
    };
    let current = state().questions.read(|data| data.settings.clone());
    let enabled = if has_non_null(&payload, "enabled") {
        bool_of(&payload, "enabled", current.enabled)
    } else {
        current.enabled
    };
    let channel_id = if has_non_null(&payload, "channelId") {
        str_of(&payload, "channelId", &current.channel_id)
    } else {
        current.channel_id.clone()
    };
    if !channel_id.trim().is_empty() && !valid_id(channel_id.trim()) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_question",
            "Nieprawidłowe ID kanału.",
        );
    }
    let hour = if has_non_null(&payload, "hour") {
        i32_of(&payload, "hour", effective_question_hour(&current))
    } else {
        effective_question_hour(&current)
    };
    let minute = if has_non_null(&payload, "minute") {
        i32_of(&payload, "minute", effective_question_minute(&current))
    } else {
        effective_question_minute(&current)
    };
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_question",
            "Nieprawidłowa godzina publikacji.",
        );
    }
    let timezone = if has_non_null(&payload, "timezone") {
        str_of(&payload, "timezone", &effective_question_timezone(&current))
    } else {
        effective_question_timezone(&current)
    };
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_question",
            "Nieprawidłowa strefa czasowa.",
        );
    }
    let selection_mode = if has_non_null(&payload, "selectionMode") {
        str_of(&payload, "selectionMode", &current.selection_mode)
    } else {
        current.selection_mode.clone()
    };
    let avoid_repeats = if has_non_null(&payload, "avoidRepeats") {
        bool_of(&payload, "avoidRepeats", current.avoid_repeats)
    } else {
        current.avoid_repeats
    };
    state().questions.write(|data| {
        data.settings.enabled = enabled;
        data.settings.channel_id = channel_id;
        data.settings.hour = hour;
        data.settings.minute = minute;
        data.settings.timezone = timezone;
        data.settings.selection_mode = selection_mode;
        data.settings.avoid_repeats = avoid_repeats;
    });
    state().questions.save();
    stores::audit_record(
        &ctx.guild_id(),
        &ctx.member_id(),
        "question.settings",
        "questions",
        None,
        None,
        Some("updated"),
        Some("success"),
        None,
    );
    ok(question_settings_json())
}

async fn publish_question_now(
    ctx: &GuildContext,
    question_id: Option<&str>,
    force: bool,
) -> Response {
    let guild_id = ctx.guild_id();
    let questions = state().questions.read(|data| data.questions.clone());
    let target_question = match question_id.filter(|id| !id.trim().is_empty()) {
        Some(id) => questions.iter().find(|question| question.id == id).cloned(),
        None => {
            let active: Vec<_> = questions
                .iter()
                .filter(|question| question.active && !question.text.trim().is_empty())
                .cloned()
                .collect();
            if active.is_empty() {
                None
            } else {
                Some(active[rand::random_range(0..active.len())].clone())
            }
        }
    };
    let Some(question) = target_question else {
        let message = "Brak aktywnej puli pytań.";
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "question.publish",
            "questions",
            question_id,
            None,
            None,
            Some("failed"),
            Some(message),
        );
        return error(StatusCode::BAD_GATEWAY, "publish_failed", message);
    };
    let settings = state().questions.read(|data| data.settings.clone());
    let channel_text = effective_question_channel(&settings);
    if channel_text.trim().is_empty() {
        let message = "Nie ustawiono kanału pytania dnia.";
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "question.publish",
            "questions",
            Some(&question.id),
            None,
            None,
            Some("failed"),
            Some(message),
        );
        return error(StatusCode::BAD_GATEWAY, "publish_failed", message);
    }
    let Ok(channel_raw) = channel_text.trim().parse::<u64>() else {
        let message = "Nieprawidłowy kanał pytania dnia.";
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "question.publish",
            "questions",
            Some(&question.id),
            None,
            None,
            Some("failed"),
            Some(message),
        );
        return error(StatusCode::BAD_GATEWAY, "publish_failed", message);
    };
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    if !force && settings.last_published_date == today {
        let message = "Pytanie dnia zostało już opublikowane dzisiaj.";
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "question.publish",
            "questions",
            Some(&question.id),
            None,
            None,
            Some("failed"),
            Some(message),
        );
        return error(StatusCode::CONFLICT, "duplicate_publish", message);
    }
    let Some(runtime) = crate::runtime::context() else {
        return error(
            StatusCode::BAD_GATEWAY,
            "publish_failed",
            "Bot nie jest polaczony z Discordem.",
        );
    };
    let config = ctx.settings();
    let ping_role = config.question_role.clone();
    let mut panel = crate::ui::brand("Pytanie dnia!")
        .banner("banner.png", crate::ui::assets::banner())
        .section_with_description(
            "attachment://icon.png",
            "Ikona Pookie-chan",
            format!("## Pytanie na dziś!\n{}", question.text),
        )
        .separator()
        .field(
            "Dołącz do rozmowy",
            format!(
                "Podziel się swoją odpowiedzią na czacie!\n-# Nowe pytanie codziennie o {:02}:{:02}",
                config.question_hour.max(0),
                config.question_minute.max(0)
            ),
        );
    if !question.category.trim().is_empty() {
        panel = panel.text(format!("`🏷️`〡Kategoria: **{}**", question.category));
    }
    if !ping_role.trim().is_empty() {
        panel = panel.text(format!("<@&{ping_role}>"));
    }
    let mut panel = panel
        .footer()
        .add_file_bytes("icon.png", crate::ui::assets::icon());
    let files = panel.take_files();
    let message = serenity::all::CreateMessage::new()
        .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
        .components(vec![serenity::all::CreateComponent::Container(
            panel.into_container(),
        )])
        .files(files);
    let sent = match serenity::all::GenericChannelId::new(channel_raw)
        .send_message(&runtime.http, message)
        .await
    {
        Ok(message) => message,
        Err(err) => {
            let message = format!("Nie udało się wysłać pytania: {err}");
            stores::audit_record(
                &guild_id,
                &ctx.member_id(),
                "question.publish",
                "questions",
                Some(&question.id),
                None,
                None,
                Some("failed"),
                Some(&message),
            );
            return error(StatusCode::BAD_GATEWAY, "publish_failed", &message);
        }
    };
    let timestamp = now();
    let message_id = sent.id.get().to_string();
    state().questions.write(|data| {
        data.settings.last_published_date = today;
        data.settings.last_published_id = question.id.clone();
        data.settings.last_published_at = timestamp;
        data.settings.last_message_id = message_id.clone();
        data.deck_ids.retain(|id| id != &question.id);
        if let Some(item) = data.questions.iter_mut().find(|item| item.id == question.id) {
            item.last_used_at = timestamp;
            item.updated_at = timestamp;
        }
        data.publications.insert(
            0,
            crate::storage::questions::QuestionPublication {
                question_id: question.id.clone(),
                question_text: question.text.clone(),
                message_id: message_id.clone(),
                channel_id: channel_text.clone(),
                at: timestamp,
                scheduled: false,
            },
        );
        data.publications.truncate(100);
    });
    state().questions.save();
    stores::audit_record(
        &guild_id,
        &ctx.member_id(),
        "question.publish",
        "questions",
        Some(&question.id),
        None,
        Some(&question.text),
        Some("success"),
        Some(&format!("messageId={message_id}")),
    );
    ok(json!({
        "success": true,
        "messageId": message_id,
        "questionId": question.id,
        "questionText": question.text,
        "channelId": channel_text,
    }))
}

async fn questions_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    if !ctx.has(security::CONFIG_VIEW) {
        return forbidden();
    }
    let manage = ctx.has(security::CONFIG_MANAGE);
    if *method != Method::GET && !manage {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let action = rest.first().copied().unwrap_or("");
    if *method == Method::GET {
        return match action {
            "" | "list" => questions_list(query),
            "settings" => ok(question_settings_json()),
            "export" => questions_export(query),
            "duplicates" => questions_duplicates(),
            "history" => questions_history(),
            other => {
                let question = state().questions.read(|data| {
                    data.questions.iter().find(|question| question.id == other).cloned()
                });
                match question {
                    Some(question) => ok(question_json(&question)),
                    None => error(
                        StatusCode::NOT_FOUND,
                        "question_not_found",
                        "Nie znaleziono pytania.",
                    ),
                }
            }
        };
    }
    if *method == Method::POST {
        if action.is_empty() {
            let payload = match parse_body_object(body) {
                Ok(value) => value,
                Err(resp) => return resp,
            };
            let text = str_of(&payload, "text", "").trim().to_string();
            if text.is_empty() || text.chars().count() > 500 {
                return question_validation_error("Treść pytania musi mieć 1-500 znaków.");
            }
            let category = str_of(&payload, "category", "").trim().to_string();
            let active = !has(&payload, "active") || bool_of(&payload, "active", true);
            let duplicate = state().questions.read(|data| {
                data.questions
                    .iter()
                    .any(|question| question.text.trim().eq_ignore_ascii_case(&text))
            });
            if duplicate {
                return question_validation_error("Pytanie o takiej treści już istnieje.");
            }
            let timestamp = now();
            let order = state()
                .questions
                .read(|data| data.questions.iter().map(|question| question.order).max().unwrap_or(0))
                + 1;
            let id = format!(
                "q{}",
                uuid::Uuid::new_v4().to_string().replace('-', "").chars().take(12).collect::<String>()
            );
            let question = crate::storage::questions::Question {
                id: id.clone(),
                text,
                category,
                active,
                created_at: timestamp,
                updated_at: timestamp,
                last_used_at: 0,
                order,
            };
            state().questions.write(|data| {
                data.questions.push(question.clone());
            });
            state().questions.save();
            stores::audit_record_full(
                &guild_id,
                &ctx.member_id(),
                "question.create",
                "questions",
                Some("question"),
                Some(&id),
                None,
                Some(&question_snapshot_json(&question)),
                Some("success"),
                None,
                true,
            );
            return json_response(StatusCode::CREATED, question_json(&question));
        }
        match action {
            "bulk" => {
                let payload = match parse_body_object(body) {
                    Ok(value) => value,
                    Err(resp) => return resp,
                };
                let bulk_action = str_of(&payload, "action", "");
                let ids = str_list(&payload, "ids");
                if ids.is_empty() {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "missing_ids",
                        "Brak zaznaczonych pytań.",
                    );
                }
                let changed = state().questions.write(|data| {
                    let before = data.questions.len();
                    match bulk_action.as_str() {
                        "delete" => {
                            data.questions.retain(|question| !ids.contains(&question.id));
                            before - data.questions.len()
                        }
                        "activate" | "deactivate" => {
                            let active = bulk_action == "activate";
                            let mut changed = 0usize;
                            for question in data.questions.iter_mut() {
                                if ids.contains(&question.id) && question.active != active {
                                    question.active = active;
                                    question.updated_at = now();
                                    changed += 1;
                                }
                            }
                            changed
                        }
                        _ => usize::MAX,
                    }
                });
                if changed == usize::MAX {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_action",
                        "Nieznana operacja masowa.",
                    );
                }
                state().questions.save();
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    &format!("question.bulk.{bulk_action}"),
                    "questions",
                    None,
                    None,
                    Some(&format!("{changed} rekordów")),
                    Some("success"),
                    None,
                );
                return ok(json!({ "changed": changed }));
            }
            "import" => {
                let payload = match parse_body_object(body) {
                    Ok(value) => value,
                    Err(resp) => return resp,
                };
                let mut items: Vec<(String, String, bool)> = Vec::new();
                if let Some(list) = payload.get("items").and_then(Value::as_array) {
                    for element in list {
                        if let Some(text) = element.as_str() {
                            items.push((text.to_string(), String::new(), true));
                        } else if element.is_object() {
                            let text = str_of(
                                element,
                                "text",
                                &str_of(element, "question", ""),
                            );
                            items.push((
                                text,
                                str_of(element, "category", ""),
                                !has(element, "active") || bool_of(element, "active", true),
                            ));
                        }
                    }
                } else if let Some(raw) = payload.get("text").and_then(Value::as_str) {
                    let raw = raw.trim();
                    if !raw.is_empty() {
                        if raw.starts_with('[') {
                            let parsed: Value = match serde_json::from_str(raw) {
                                Ok(value) => value,
                                Err(_) => {
                                    return error(
                                        StatusCode::BAD_REQUEST,
                                        "invalid_json",
                                        "Nieprawidłowy JSON importu.",
                                    );
                                }
                            };
                            let Some(array) = parsed.as_array() else {
                                return error(
                                    StatusCode::BAD_REQUEST,
                                    "invalid_json",
                                    "Nieprawidłowy JSON importu.",
                                );
                            };
                            for element in array {
                                if let Some(text) = element.as_str() {
                                    items.push((text.to_string(), String::new(), true));
                                } else if element.is_object() {
                                    items.push((
                                        str_of(element, "text", ""),
                                        str_of(element, "category", ""),
                                        true,
                                    ));
                                }
                            }
                        } else {
                            for line in raw.lines() {
                                let mut value = line.trim().to_string();
                                if value.is_empty() {
                                    continue;
                                }
                                let mut category = String::new();
                                if let Some(index) = value.find('|')
                                    && index > 0
                                {
                                    category = value[..index].trim().to_string();
                                    value = value[index + 1..].trim().to_string();
                                }
                                if !value.is_empty() {
                                    items.push((value, category, true));
                                }
                            }
                        }
                    }
                }
                if items.len() > 1000 {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "too_many_items",
                        "Maksymalnie 1000 pytań w jednym imporcie.",
                    );
                }
                let replace = bool_of(&payload, "replace", false);
                if replace && items.is_empty() {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "empty_replace",
                        "Zastąpienie puli wymaga co najmniej jednego pytania.",
                    );
                }
                let dry_run = bool_of(&payload, "dryRun", false);
                let existing = state().questions.read(|data| data.questions.clone());
                let existing_keys: std::collections::HashSet<String> = existing
                    .iter()
                    .map(|question| question.text.trim().to_lowercase())
                    .collect();
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut duplicates: Vec<String> = Vec::new();
                let mut invalid: Vec<String> = Vec::new();
                let mut valid: Vec<(String, String, bool)> = Vec::new();
                let mut skipped = 0usize;
                let parsed = items.len();
                for (text, category, active) in items {
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() || trimmed.chars().count() > 500 {
                        invalid.push(text);
                        skipped += 1;
                        continue;
                    }
                    let key = trimmed.to_lowercase();
                    if (!replace && existing_keys.contains(&key)) || !seen.insert(key) {
                        duplicates.push(trimmed);
                        skipped += 1;
                        continue;
                    }
                    valid.push((trimmed, category.trim().to_string(), active));
                }
                let imported = valid.len();
                let total_after = if replace {
                    imported
                } else {
                    existing.len() + imported
                };
                if !dry_run {
                    let timestamp = now();
                    let mut order = if replace {
                        1
                    } else {
                        existing
                            .iter()
                            .map(|question| question.order)
                            .max()
                            .unwrap_or(0)
                            + 1
                    };
                    state().questions.write(|data| {
                        if replace {
                            data.questions.clear();
                            order = 1;
                        }
                        for (index, (text, category, active)) in valid.into_iter().enumerate() {
                            let id = format!(
                                "q{}",
                                uuid::Uuid::new_v4().to_string().replace('-', "").chars().take(12).collect::<String>()
                            );
                            data.questions.push(crate::storage::questions::Question {
                                id,
                                text,
                                category,
                                active,
                                created_at: timestamp,
                                updated_at: timestamp,
                                last_used_at: 0,
                                order: order + index as i32,
                            });
                        }
                    });
                    state().questions.save();
                    stores::audit_record(
                        &guild_id,
                        &ctx.member_id(),
                        "question.import",
                        "questions",
                        None,
                        None,
                        Some(&format!("{imported} dodanych, {skipped} pominiętych")),
                        Some("success"),
                        Some(if replace { "replace" } else { "append" }),
                    );
                }
                return ok(json!({
                    "dryRun": dry_run,
                    "replace": replace,
                    "parsed": parsed,
                    "imported": imported,
                    "skipped": skipped,
                    "totalAfter": total_after,
                    "duplicates": duplicates,
                    "invalid": invalid,
                }));
            }
            "reorder" => {
                let payload = match parse_body_object(body) {
                    Ok(value) => value,
                    Err(resp) => return resp,
                };
                let ids = str_list(&payload, "ids");
                if ids.is_empty() {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "missing_ids",
                        "Brak kolejności pytań.",
                    );
                }
                state().questions.write(|data| {
                    for (index, id) in ids.iter().enumerate() {
                        if let Some(question) = data.questions.iter_mut().find(|question| &question.id == id) {
                            question.order = index as i32 + 1;
                            question.updated_at = now();
                        }
                    }
                });
                state().questions.save();
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    "question.reorder",
                    "questions",
                    None,
                    None,
                    Some(&format!("{} rekordów", ids.len())),
                    Some("success"),
                    None,
                );
                return ok(json!({}));
            }
            "settings" => return questions_settings(ctx, body),
            "publish" => {
                let payload = match parse_body_object(body) {
                    Ok(value) => value,
                    Err(resp) => return resp,
                };
                let id = str_of(&payload, "id", "");
                let force = bool_of(&payload, "force", false);
                return publish_question_now(
                    ctx,
                    if id.trim().is_empty() { None } else { Some(id.as_str()) },
                    force,
                )
                .await;
            }
            _ => {
                return error(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "Nie znaleziono akcji pytań.",
                );
            }
        }
    }
    if *method == Method::PATCH || *method == Method::PUT {
        if action == "settings" {
            return questions_settings(ctx, body);
        }
        if action.is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "missing_id",
                "Brak identyfikatora pytania.",
            );
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let before = state().questions.read(|data| {
            data.questions.iter().find(|question| question.id == action).cloned()
        });
        let Some(before) = before else {
            return error(
                StatusCode::NOT_FOUND,
                "question_not_found",
                "Nie znaleziono pytania.",
            );
        };
        let previous = question_snapshot_json(&before);
        let new_text = if has(&payload, "text") {
            Some(str_of(&payload, "text", "").trim().to_string())
        } else {
            None
        };
        if let Some(text) = &new_text
            && (text.is_empty() || text.chars().count() > 500)
        {
            return question_validation_error("Treść pytania musi mieć 1-500 znaków.");
        }
        if let Some(text) = &new_text {
            let duplicate = state().questions.read(|data| {
                data.questions.iter().any(|question| {
                    question.id != action && question.text.trim().eq_ignore_ascii_case(text)
                })
            });
            if duplicate {
                return question_validation_error("Pytanie o takiej treści już istnieje.");
            }
        }
        let updated = state().questions.write(|data| {
            let question = data.questions.iter_mut().find(|question| question.id == action)?;
            if let Some(text) = new_text {
                question.text = text;
            }
            if has(&payload, "category") {
                question.category = str_of(&payload, "category", "");
            }
            if has(&payload, "active") {
                question.active = bool_of(&payload, "active", question.active);
            }
            question.updated_at = now();
            Some(question.clone())
        });
        state().questions.save();
        let Some(question) = updated else {
            return error(
                StatusCode::NOT_FOUND,
                "question_not_found",
                "Nie znaleziono pytania.",
            );
        };
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "question.update",
            "questions",
            Some("question"),
            Some(&question.id),
            Some(&previous),
            Some(&question_snapshot_json(&question)),
            Some("success"),
            None,
            true,
        );
        return ok(question_json(&question));
    }
    if *method == Method::DELETE {
        if action.is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "missing_id",
                "Brak identyfikatora pytania.",
            );
        }
        let question = state().questions.read(|data| {
            data.questions.iter().find(|question| question.id == action).cloned()
        });
        let Some(question) = question else {
            return error(
                StatusCode::NOT_FOUND,
                "question_not_found",
                "Nie znaleziono pytania.",
            );
        };
        let snapshot = question_snapshot_json(&question);
        state().questions.write(|data| {
            data.questions.retain(|item| item.id != action);
        });
        state().questions.save();
        stores::audit_record_full(
            &guild_id,
            &ctx.member_id(),
            "question.delete",
            "questions",
            Some("question"),
            Some(action),
            Some(&snapshot),
            None,
            Some("success"),
            None,
            true,
        );
        return ok(json!({}));
    }
    method_not_allowed(Some("GET, POST, PATCH, DELETE"))
}

// ------------------------------------------------------------------ config

pub(crate) fn flatten_config(value: &Value, prefix: &str, out: &mut Map<String, Value>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                match child {
                    Value::Object(_) => flatten_config(child, &path, out),
                    _ => {
                        out.insert(path, child.clone());
                    }
                }
            }
        }
        _ if !prefix.is_empty() => {
            out.insert(prefix.to_string(), value.clone());
        }
        _ => {}
    }
}

pub(crate) fn editable_config_key(key: &str) -> bool {
    if key.trim().is_empty() {
        return false;
    }
    let lower = key.to_lowercase();
    if lower.contains("token") || lower.contains("secret") || lower.contains("password") {
        return false;
    }
    !key.starts_with("web.oauth") && !key.starts_with("web.auth")
}

pub(crate) fn config_settings_value() -> Value {
    let snapshot = state().config.snapshot();
    let mut flattened = Map::new();
    flatten_config(&snapshot, "", &mut flattened);
    let mut result = Map::new();
    for (key, value) in flattened {
        if editable_config_key(&key) {
            result.insert(key, value);
        }
    }
    Value::Object(result)
}

fn config_revisions() -> &'static Mutex<HashMap<String, i64>> {
    static REVISIONS: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    REVISIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn config_revision(guild_id: &str) -> i64 {
    config_revisions()
        .lock()
        .ok()
        .and_then(|map| map.get(guild_id).copied())
        .unwrap_or(0)
}

fn bump_config_revision(guild_id: &str) -> i64 {
    if let Ok(mut map) = config_revisions().lock() {
        let entry = map.entry(guild_id.to_string()).or_insert(0);
        *entry += 1;
        return *entry;
    }
    1
}

async fn config_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    match rest.first().copied().unwrap_or("") {
        "schema" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            let mut items = config_schema_entries(&guild_id);
            let module = q(query, "module", "").to_lowercase();
            if !module.is_empty() {
                items.retain(|item| item.get("module").and_then(Value::as_str).map(|m| m.to_lowercase()) == Some(module.clone()));
            }
            let revision = config_revision(&guild_id);
            for item in &mut items {
                if let Some(object) = item.as_object_mut() {
                    object.insert("configVersion".into(), json!(revision));
                }
            }
            return ok(json!({ "items": items, "revision": revision }));
        }
        "coverage" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            return ok(config_coverage_report(&guild_id));
        }
        "search" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            let term = q(query, "q", "").trim().to_lowercase();
            let module = q(query, "module", "").trim().to_lowercase();
            let changed_only = q_bool(query, "changed");
            let mut items = config_schema_entries(&guild_id);
            items.retain(|item| {
                if changed_only && !item.get("changed").and_then(Value::as_bool).unwrap_or(false) { return false; }
                let entry_module = item.get("module").and_then(Value::as_str).unwrap_or("").to_lowercase();
                if !module.is_empty() && entry_module != module { return false; }
                if term.is_empty() { return true; }
                let key = item.get("key").and_then(Value::as_str).unwrap_or("").to_lowercase();
                let label = item.get("label").and_then(Value::as_str).unwrap_or("").to_lowercase();
                let description = item.get("description").and_then(Value::as_str).unwrap_or("").to_lowercase();
                let id = item.get("id").and_then(Value::as_str).unwrap_or("").to_lowercase();
                key.contains(&term) || label.contains(&term) || description.contains(&term) || id.contains(&term) || entry_module.contains(&term)
            });
            return ok(json!({ "items": items, "total": items.len() }));
        }
        "history" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            let module = q(query, "module", "").trim().to_lowercase();
            let limit = clamp_i64(q_int(query, "limit", 50), 1, 200) as usize;
            let offset = q_int(query, "offset", 0).max(0) as usize;
            let (items, total) = versioning::history(&guild_id, (!module.is_empty()).then_some(module.as_str()), limit, offset);
            return ok(json!({ "items": items, "total": total, "limit": limit, "offset": offset }));
        }
        "version" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            let Some(raw) = rest.get(1) else { return error(StatusCode::BAD_REQUEST, "bad_request", "Brak numeru wersji."); };
            let Ok(number) = raw.parse::<i64>() else { return error(StatusCode::BAD_REQUEST, "bad_request", "Nieprawidłowy numer wersji."); };
            return match versioning::version(&guild_id, number) {
                Some(item) => ok(item),
                None => error(StatusCode::NOT_FOUND, "version_not_found", "Nie znaleziono wersji konfiguracji."),
            };
        }
        "compare" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            let a = q_int(query, "a", 0);
            let b = q_int(query, "b", 0);
            let Some(left) = versioning::version(&guild_id, a) else { return error(StatusCode::NOT_FOUND, "version_not_found", "Nie znaleziono pierwszej wersji."); };
            let Some(right) = versioning::version(&guild_id, b) else { return error(StatusCode::NOT_FOUND, "version_not_found", "Nie znaleziono drugiej wersji."); };
            let changes = versioning::diff(left.get("snapshot").unwrap_or(&Value::Null), right.get("snapshot").unwrap_or(&Value::Null));
            return ok(json!({ "a": left, "b": right, "changes": changes }));
        }
        "export" => {
            if !ctx.has(security::CONFIG_VIEW) { return forbidden(); }
            if *method != Method::GET { return method_not_allowed(Some("GET")); }
            let exported = json!({
                "format": "pookie-config-export",
                "version": 1,
                "guildId": guild_id,
                "exportedAt": now(),
                "settings": config_settings_value(),
                "modules": {
                    "economy": crate::storage::economy::get_settings(&guild_id),
                    "collection": crate::storage::collection::get_settings(&guild_id),
                    "auction": crate::storage::progression::auction_settings(&guild_id),
                    "quests": crate::storage::progression::quest_settings(&guild_id),
                    "effects": crate::storage::progression::effect_settings(&guild_id),
                },
            });
            return ok(exported);
        }
        "import" => {
            if !ctx.has(security::CONFIG_MANAGE) { return forbidden(); }
            if *method != Method::POST { return method_not_allowed(Some("POST")); }
            let payload = match parse_body_object(body) { Ok(value) => value, Err(resp) => return resp };
            let settings_payload = payload.get("settings").and_then(Value::as_object).cloned().unwrap_or_default();
            let allowed: std::collections::HashSet<String> = config_settings_value().as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();
            let current = config_settings_value();
            let mut candidate = current.as_object().cloned().unwrap_or_default();
            for (key, value) in settings_payload {
                if !allowed.contains(&key) || !editable_config_key(&key) {
                    return field_error(StatusCode::BAD_REQUEST, "invalid_setting", &format!("Nie można zaimportować ustawienia: {key}"), &key, "To ustawienie nie jest edytowalne z panelu lub nie istnieje.");
                }
                candidate.insert(key, value);
            }
            let candidate = Value::Object(candidate);
            let changes = versioning::diff(&current, &candidate);
            if payload.get("dryRun").and_then(Value::as_bool).unwrap_or(false) || q_bool(query, "dryRun") {
                return ok(json!({ "ok": true, "dryRun": true, "changes": changes }));
            }
            if changes.is_empty() { return error(StatusCode::BAD_REQUEST, "nothing_to_change", "Import nie zawiera zmian."); }
            for change in &changes {
                if let Some(key) = change.get("key").and_then(Value::as_str)
                    && let Some(value) = candidate.get(key)
                {
                    state().config.set(key, value.clone());
                }
            }
            let _ = tokio::task::spawn_blocking(|| { state().config.save(); state().reload_settings(); }).await;
            let after = config_settings_value();
            let reason = str_of(&payload, "reason", "Import konfiguracji");
            record_config_version(&guild_id, &ctx.member_id(), "config", &current, &after, &reason);
            let revision = bump_config_revision(&guild_id);
            return ok(json!({ "ok": true, "changed": changes, "revision": revision }));
        }
        "restore" => {
            if !ctx.has(security::CONFIG_MANAGE) { return forbidden(); }
            if *method != Method::POST { return method_not_allowed(Some("POST")); }
            let payload = match parse_body_object(body) { Ok(value) => value, Err(resp) => return resp };
            let version_number = i64_of(&payload, "version", 0);
            let reason = str_of(&payload, "reason", "Przywrócenie konfiguracji");
            let Some(version) = versioning::version(&guild_id, version_number) else { return error(StatusCode::NOT_FOUND, "version_not_found", "Nie znaleziono wersji konfiguracji."); };
            let module = str_of(&version, "module", "");
            let snapshot = version.get("snapshot").cloned().unwrap_or(Value::Null);
            let keys: Vec<String> = payload.get("keys").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            let result = restore_config_version(ctx, &module, &snapshot, &keys, &reason);
            return match result {
                Ok(diff) => ok(json!({ "ok": true, "module": module, "changes": diff, "revision": bump_config_revision(&guild_id) })),
                Err(err) => error(StatusCode::BAD_REQUEST, "restore_failed", &err),
            };
        }
        _ => {}
    }
    if rest.first() == Some(&"validate") {
        if !ctx.has(security::CONFIG_VIEW) {
            return forbidden();
        }
        if *method == Method::POST {
            let actor_id = ctx.member_id();
            let actor_name = ctx.member_name();
            let result = match web_blocking(move || {
                release::validate_and_record(&actor_id, &actor_name, &guild_id)
            })
            .await
            {
                Ok(result) => result,
                Err(resp) => return resp,
            };
            return ok(result);
        }
        return ok(release::validate_config(Some(&guild_id)));
    }
    if *method == Method::GET {
        if !ctx.has(security::CONFIG_VIEW) {
            return forbidden();
        }
        let settings = ctx.settings();
        return ok(json!({
            "wrapped": {
                "enabled": settings.wrapped_enabled,
                "channelId": settings.wrapped_channel,
                "weeklyEnabled": settings.wrapped_weekly_enabled,
                "monthlyEnabled": settings.wrapped_monthly_enabled,
                "yearlyEnabled": settings.wrapped_yearly_enabled,
                "allowOtherUsers": settings.wrapped_allow_other_user,
            },
            "moderation": {
                "logChannel": settings.mod_log_channel,
                "warnLimit": settings.warn_limit,
            },
            "settings": config_settings_value(),
            "revision": config_revision(&guild_id),
            "note": "Panel edytuje bezpieczne ustawienia config.toml. Zmiany hosta/portu wymagają restartu.",
        }));
    }
    if *method != Method::PATCH {
        return method_not_allowed(Some("GET, PATCH"));
    }
    if !ctx.has(security::CONFIG_MANAGE) {
        return forbidden();
    }
    let payload = match parse_body_object(body) {
        Ok(value) => value,
        Err(resp) => return resp,
    };
    let current_revision = config_revision(&guild_id);
    if has_non_null(&payload, "revision")
        && i64_of(&payload, "revision", current_revision) != current_revision
    {
        return json_response(
            StatusCode::CONFLICT,
            json!({
                "error": {
                    "code": "config_conflict",
                    "message": "Konfiguracja została zmieniona w innej sesji. Odśwież dane przed zapisem.",
                },
                "revision": current_revision,
                "settings": config_settings_value(),
            }),
        );
    }
    let allowed: std::collections::HashSet<String> = {
        let snapshot = state().config.snapshot();
        let mut flattened = Map::new();
        flatten_config(&snapshot, "", &mut flattened);
        flattened
            .keys()
            .filter(|key| editable_config_key(key))
            .cloned()
            .collect()
    };
    let mut pending: Vec<(String, Value)> = Vec::new();
    if let Some(settings) = payload.get("settings").and_then(Value::as_object) {
        for (key, value) in settings {
            if !allowed.contains(key) {
                return field_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_setting",
                    &format!("Nie można edytować ustawienia: {key}"),
                    key,
                    "To ustawienie nie jest edytowalne z panelu.",
                );
            }
            pending.push((key.clone(), value.clone()));
        }
    }
    let before_snapshot = config_settings_value();
    let mut changed = Map::new();
    for (key, value) in pending {
        state().config.set(&key, value.clone());
        changed.insert(key, value);
    }
    let settings = ctx.settings();
    for (field, key) in [
        ("wrappedEnabled", "wrapped.enabled"),
        ("wrappedWeeklyEnabled", "wrapped.weekly.enabled"),
        ("wrappedMonthlyEnabled", "wrapped.monthly.enabled"),
        ("wrappedYearlyEnabled", "wrapped.yearly.enabled"),
        (
            "wrappedAllowOtherUsers",
            "wrapped.privacy.allow-other-user-wrapped",
        ),
    ] {
        if has_non_null(&payload, field) {
            let value = bool_of(&payload, field, false);
            state().config.set_bool(key, value);
            changed.insert(field.to_string(), json!(value));
        }
    }
    if has_non_null(&payload, "wrappedChannelId") {
        let value = str_of(&payload, "wrappedChannelId", "");
        if !value.trim().is_empty()
            && (!valid_id(value.trim()) || guild_channel(&ctx.guild, value.trim()).is_none())
        {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_channel",
                "Nieprawidłowe ID kanału.",
            );
        }
        state().config.set_string("wrapped.channel-id", value.trim());
        changed.insert("wrappedChannelId".into(), json!(value.trim()));
    }
    if has_non_null(&payload, "moderationLogChannel") {
        let value = str_of(&payload, "moderationLogChannel", "");
        if !value.trim().is_empty()
            && (!valid_id(value.trim()) || guild_channel(&ctx.guild, value.trim()).is_none())
        {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_channel",
                "Nieprawidłowe ID kanału.",
            );
        }
        state()
            .config
            .set_string("discord.moderation.log-channel", value.trim());
        changed.insert("moderationLogChannel".into(), json!(value.trim()));
    }
    if has_non_null(&payload, "warnLimit") {
        let value = clamp_i64(i64_of(&payload, "warnLimit", settings.warn_limit as i64), 1, 100);
        state().config.set_i64("discord.moderation.warn-limit", value);
        changed.insert("warnLimit".into(), json!(value));
    }
    if changed.is_empty() {
        return error(
            StatusCode::BAD_REQUEST,
            "nothing_to_change",
            "Brak dozwolonych pól do zmiany.",
        );
    }
    let _ = tokio::task::spawn_blocking(|| {
        state().config.save();
        state().reload_settings();
    })
    .await;
    let changed_value = Value::Object(changed);
    let after_snapshot = config_settings_value();
    let reason = str_of(&payload, "reason", "");
    record_config_version(&guild_id, &ctx.member_id(), "config", &before_snapshot, &after_snapshot, &reason);
    stores::audit_record(
        &guild_id,
        &ctx.member_id(),
        "config.update",
        "config",
        Some(&guild_id),
        None,
        Some(&json_to_string(&changed_value)),
        Some("success"),
        (!reason.trim().is_empty()).then_some(reason.as_str()),
    );
    let next_revision = bump_config_revision(&guild_id);
    ok(json!({
        "ok": true,
        "changed": changed_value,
        "revision": next_revision,
    }))
}

// ------------------------------------------------------------------ templates (Message Template Studio)

fn templates_resource(
    ctx: &GuildContext,
    rest: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    let id = rest.first().copied().unwrap_or("");
    if id.is_empty() {
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        if !ctx.has(security::CONFIG_VIEW) {
            return forbidden();
        }
        let items = crate::storage::templates::definitions(&guild_id);
        let overridden = items
            .iter()
            .filter(|item| item.get("overridden").and_then(Value::as_bool) == Some(true))
            .count();
        return ok(json!({
            "items": items,
            "total": items.len(),
            "overridden": overridden,
            "guildId": guild_id,
        }));
    }
    let action = rest.get(1).copied().unwrap_or("");
    if action == "preview" {
        if !ctx.has(security::CONFIG_VIEW) {
            return forbidden();
        }
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let content = payload.get("content").and_then(Value::as_str);
        let samples = payload.get("samples");
        return match crate::storage::templates::preview(&guild_id, id, content, samples) {
            Ok(result) => ok(result),
            Err(err) => error(StatusCode::BAD_REQUEST, "template_preview_failed", &err),
        };
    }
    if action == "history" {
        if !ctx.has(security::CONFIG_VIEW) {
            return forbidden();
        }
        if *method != Method::GET {
            return method_not_allowed(Some("GET"));
        }
        let limit = clamp_i64(q_int(query, "limit", 20), 1, 100) as usize;
        let items = crate::storage::templates::history(&guild_id, id, limit);
        return ok(json!({ "items": items, "templateId": id }));
    }
    if matches!(action, "reset" | "restore") {
        if !ctx.has(security::CONFIG_MANAGE) {
            return forbidden();
        }
        if *method != Method::POST {
            return method_not_allowed(Some("POST"));
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let default_reason = if action == "reset" {
            "Reset szablonu do domyślnego"
        } else {
            "Przywrócenie wersji szablonu"
        };
        let reason = str_of(&payload, "reason", default_reason);
        let before = crate::storage::templates::effective_content(&guild_id, id);
        let result = if action == "reset" {
            crate::storage::templates::reset_override(&guild_id, id, &ctx.member_id(), &reason)
        } else {
            let version = i64_of(&payload, "version", 0);
            if version <= 0 {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid_version",
                    "Podaj numer wersji do przywrócenia.",
                );
            }
            crate::storage::templates::restore_version(
                &guild_id,
                id,
                version,
                &ctx.member_id(),
                &reason,
            )
        };
        return match result {
            Ok(template) => {
                let after = template
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    if action == "reset" {
                        "template.reset"
                    } else {
                        "template.restore"
                    },
                    "templates",
                    Some(id),
                    before.as_deref(),
                    Some(&after),
                    Some("success"),
                    Some(&reason),
                );
                ok(json!({ "ok": true, "template": template }))
            }
            Err(err) => error(StatusCode::BAD_REQUEST, "template_update_failed", &err),
        };
    }
    if *method == Method::GET {
        if !ctx.has(security::CONFIG_VIEW) {
            return forbidden();
        }
        return match crate::storage::templates::template(&guild_id, id) {
            Some(item) => ok(item),
            None => error(
                StatusCode::NOT_FOUND,
                "template_not_found",
                "Nie znaleziono szablonu wiadomości.",
            ),
        };
    }
    if *method == Method::PATCH || *method == Method::PUT {
        if !ctx.has(security::CONFIG_MANAGE) {
            return forbidden();
        }
        let payload = match parse_body_object(body) {
            Ok(value) => value,
            Err(resp) => return resp,
        };
        let Some(content) = payload.get("content").and_then(Value::as_str) else {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_content",
                "Pole content musi być tekstem.",
            );
        };
        let reason = str_of(&payload, "reason", "Edycja szablonu wiadomości");
        let before = crate::storage::templates::effective_content(&guild_id, id);
        return match crate::storage::templates::set_override(
            &guild_id,
            id,
            content,
            &ctx.member_id(),
            &reason,
        ) {
            Ok(template) => {
                let version = template.get("version").cloned().unwrap_or(Value::Null);
                stores::audit_record(
                    &guild_id,
                    &ctx.member_id(),
                    "template.update",
                    "templates",
                    Some(id),
                    before.as_deref(),
                    Some(content),
                    Some("success"),
                    Some(&reason),
                );
                ok(json!({ "ok": true, "template": template, "version": version }))
            }
            Err(err) => error(StatusCode::BAD_REQUEST, "template_update_failed", &err),
        };
    }
    method_not_allowed(Some("GET, PATCH, PUT, POST"))
}

// ------------------------------------------------------------------ messages

fn broadcast_panel(text: &str, author: &str) -> crate::ui::Panel {
    crate::ui::warn("Ogłoszenie")
        .text(crate::ui::trim(text, 3000))
        .small(format!("Opublikował {author}"))
        .footer()
        .buttons(vec![crate::ui::button(
            "broadcast_edit",
            "Edytuj",
            serenity::all::ButtonStyle::Secondary,
        )])
}

fn is_automatic_channel(guild: &serenity::all::Guild, settings: &Settings, channel_id: &str) -> bool {
    if [
        settings.welcome_channel.as_str(),
        settings.rules_channel.as_str(),
        settings.question_channel.as_str(),
        settings.anime_channel.as_str(),
        settings.wrapped_channel.as_str(),
        settings.log_channel.as_str(),
        settings.mod_log_channel.as_str(),
        settings.ticket_channel.as_str(),
        settings.level_up_channel.as_str(),
        settings.weekly_channel.as_str(),
    ]
    .iter()
    .any(|value| !value.trim().is_empty() && *value == channel_id)
    {
        return true;
    }
    if let Ok(category_raw) = settings.ticket_category.trim().parse::<u64>() {
        let category_id = serenity::all::ChannelId::new(category_raw);
        if guild
            .viewable_channels
            .iter()
            .any(|channel| channel.parent_id == Some(category_id) && channel.id.get().to_string() == channel_id)
        {
            return true;
        }
    }
    false
}

fn is_automatic_message(content: &str) -> bool {
    let lower = content.to_lowercase();
    lower.contains("awansowal")
        || lower.contains("awansował")
        || lower.contains("nowy poziom")
        || lower.contains("silly wrapped")
        || lower.contains("losowanie zakonczone")
        || lower.contains("losowanie zakończone")
        || lower.contains("witaj w")
        || lower.contains("witaj na")
}

async fn bot_messages(
    ctx: &GuildContext,
    channel_id: &str,
    stored: Option<&crate::models::Announcement>,
) -> Value {
    let settings = ctx.settings();
    if channel_id.trim().is_empty() {
        return json!({ "items": [] });
    }
    if is_automatic_channel(&ctx.guild, &settings, channel_id) {
        return json!({
            "items": [],
            "excluded": true,
            "reason": "Ten kanał jest kanałem automatycznych wiadomości (powitania, tickety, logi, Wrapped, pytania lub anime).",
        });
    }
    let Some(_channel) = guild_channel(&ctx.guild, channel_id) else {
        return json!({ "items": [] });
    };
    let Ok(raw) = channel_id.parse::<u64>() else {
        return json!({ "items": [] });
    };
    let Some(runtime) = crate::runtime::context() else {
        return json!({ "items": [] });
    };
    let bot_id = runtime.cache.current_user().id;
    let stored_id = stored.map(|item| item.message_id.clone()).unwrap_or_default();
    let mut items = Vec::new();
    match serenity::all::GenericChannelId::new(raw)
        .messages(&runtime.http, serenity::all::GetMessages::new().limit(30))
        .await
    {
        Ok(messages) => {
            for message in messages {
                if message.author.id != bot_id {
                    continue;
                }
                let content = message.content.to_string();
                if is_automatic_message(&content) {
                    continue;
                }
                let id = message.id.get().to_string();
                let author = message
                    .member
                    .as_ref()
                    .and_then(|member| member.nick.as_ref().map(|nick| nick.to_string()))
                    .unwrap_or_else(|| message.author.display_name().to_string());
                items.push(json!({
                    "id": id,
                    "content": truncate_suffix(&content, 300),
                    "timestamp": message.timestamp.unix_timestamp(),
                    "author": author,
                    "avatar": message.author.avatar_url().unwrap_or_else(|| message.author.default_avatar_url()),
                    "attachments": message.attachments.len(),
                    "jumpUrl": format!("https://discord.com/channels/{}/{}/{}", ctx.guild_id(), channel_id, id),
                    "stored": id == stored_id,
                    "panel": stored.is_some_and(|stored| stored.panel && id == stored_id),
                    "hasComponents": !message.components.is_empty(),
                }));
            }
            json!({ "items": items })
        }
        Err(err) => json!({ "items": [], "error": err.to_string() }),
    }
}

async fn messages_resource(
    ctx: &GuildContext,
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let guild_id = ctx.guild_id();
    if *method == Method::GET {
        if !ctx.has(security::MESSAGES_CREATE) {
            return forbidden();
        }
        let channel_id = q(query, "channelId", "").to_string();
        let stored = if channel_id.trim().is_empty() {
            None
        } else {
            state().broadcasts.read(|map| map.get(&channel_id).cloned())
        };
        let mut result = json!({
            "channelId": channel_id,
            "exists": stored.is_some(),
        });
        if let Some(stored) = &stored
            && let Some(obj) = result.as_object_mut()
        {
            obj.insert("messageId".into(), json!(stored.message_id));
            obj.insert("text".into(), json!(stored.text));
            obj.insert("panel".into(), json!(stored.panel));
            if !stored.spec.trim().is_empty()
                && let Ok(spec) = serde_json::from_str::<Value>(&stored.spec)
            {
                obj.insert("spec".into(), spec);
            }
        }
        let recent = bot_messages(ctx, &channel_id, stored.as_ref()).await;
        if let Some(obj) = result.as_object_mut() {
            obj.insert("recent".into(), recent);
        }
        return ok(result);
    }
    if *method == Method::DELETE {
        if !ctx.has(security::MESSAGES_PUBLISH) {
            return forbidden();
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let channel_id = {
            let from_body = str_of(&payload, "channelId", "");
            if from_body.trim().is_empty() {
                q(query, "channelId", "").to_string()
            } else {
                from_body
            }
        };
        if channel_id.trim().is_empty() {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_channel",
                "Nieprawidłowe ID kanału.",
            );
        }
        let existing = state()
            .broadcasts
            .read(|map| map.get(channel_id.trim()).cloned());
        let Some(existing) = existing else {
            return error(
                StatusCode::NOT_FOUND,
                "not_found",
                "Brak ogłoszenia dla tego kanału.",
            );
        };
        let Some(runtime) = crate::runtime::context() else {
            return error(
                StatusCode::BAD_GATEWAY,
                "discord_error",
                "Bot nie jest polaczony z Discordem.",
            );
        };
        if let Ok(message_id_raw) = existing.message_id.parse::<u64>() {
            let channel_generic = serenity::all::GenericChannelId::new(
                channel_id.trim().parse::<u64>().unwrap_or(0),
            );
            if let Err(err) = channel_generic
                .delete_message(
                    &runtime.http,
                    serenity::all::MessageId::new(message_id_raw),
                )
                .await
            {
                return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
            }
        }
        state().broadcasts.write(|map| {
            map.remove(channel_id.trim());
        });
        state().broadcasts.save();
        stores::audit_record(
            &guild_id,
            &ctx.member_id(),
            "message.delete",
            "messages",
            Some(channel_id.trim()),
            Some(&existing.message_id),
            None,
            Some("success"),
            None,
        );
        return ok(json!({ "ok": true }));
    }
    if *method != Method::POST && *method != Method::PATCH {
        return method_not_allowed(Some("GET, POST, PATCH, DELETE"));
    }
    let required = if *method == Method::PATCH {
        security::MESSAGES_PUBLISH
    } else {
        security::MESSAGES_CREATE
    };
    if !ctx.has(required) {
        return forbidden();
    }
    let payload = match parse_body_object(body) {
        Ok(value) => value,
        Err(resp) => return resp,
    };
    let channel_id = str_of(&payload, "channelId", "");
    let text = str_of(&payload, "text", "");
    let import_id = str_of(&payload, "messageId", "");
    let spec_element = payload.get("spec");
    let has_spec = spec_element.is_some_and(|value| {
        if value.is_null() {
            false
        } else if value.is_object() {
            true
        } else {
            string_value(value).is_some_and(|text| !text.trim().is_empty())
        }
    });
    let spec_json = if has_spec {
        match spec_element {
            Some(value) if value.is_string() => string_value(value).unwrap_or_default(),
            Some(value) => value.to_string(),
            None => String::new(),
        }
    } else {
        String::new()
    };
    if has_spec && spec_json.chars().count() > 100_000 {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_spec",
            "Specyfikacja wiadomości jest zbyt duża.",
        );
    }
    if !valid_id(channel_id.trim()) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_channel",
            "Nieprawidłowe ID kanału.",
        );
    }
    if !import_id.trim().is_empty() && !valid_id(import_id.trim()) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_message_id",
            "Nieprawidłowe Message ID.",
        );
    }
    let Some(channel_view) = guild_channel(&ctx.guild, channel_id.trim()).cloned() else {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_channel",
            "Kanał nie istnieje lub brak uprawnień.",
        );
    };
    if !matches!(
        channel_view.base.kind,
        serenity::all::ChannelType::Text | serenity::all::ChannelType::News
    ) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_channel",
            "Kanał nie istnieje lub brak uprawnień.",
        );
    }
    let existing = state().broadcasts.read(|map| map.get(channel_id.trim()).cloned());
    if *method == Method::POST && import_id.trim().is_empty() {
        if !has_spec && (text.trim().is_empty() || text.chars().count() > 1800) {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_message",
                "Treść musi mieć 1-1800 znaków.",
            );
        }
        if let Some(existing) = &existing {
            return json_response(
                StatusCode::CONFLICT,
                json!({
                    "error": {
                        "code": "announcement_exists",
                        "message": "Na tym kanale istnieje już ogłoszenie. Edytuj je zamiast wysyłać nowe.",
                        "messageId": existing.message_id,
                    }
                }),
            );
        }
    } else if *method == Method::PATCH
        && !has_spec && (text.trim().is_empty() || text.chars().count() > 1800) {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid_message",
                "Treść musi mieć 1-1800 znaków.",
            );
        }
    let Some(runtime) = crate::runtime::context() else {
        return error(
            StatusCode::BAD_GATEWAY,
            "discord_error",
            "Bot nie jest polaczony z Discordem.",
        );
    };
    let actor = ctx.member_name();
    let channel_generic = serenity::all::GenericChannelId::new(
        channel_id.trim().parse::<u64>().unwrap_or(0),
    );
    let message_id: String;
    let action: &'static str;
    if !import_id.trim().is_empty() {
        let raw_message_id = import_id.trim().parse::<u64>().unwrap_or(0);
        match channel_generic
            .message(
                &runtime.http,
                serenity::all::MessageId::new(raw_message_id),
            )
            .await
        {
            Ok(imported) => {
                message_id = raw_message_id.to_string();
                let content = imported.content.to_string();
                state().broadcasts.write(|map| {
                    map.insert(
                        channel_id.trim().to_string(),
                        crate::models::Announcement {
                            message_id: message_id.clone(),
                            text: content,
                            spec: String::new(),
                            panel: true,
                        },
                    );
                });
                state().broadcasts.save();
                action = "message.import";
            }
            Err(err) => {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "discord_error",
                    &format!("Nie udało się zaimportować wiadomości: {err}"),
                );
            }
        }
    } else if has_spec {
        if *method == Method::PATCH {
            let Some(existing) = existing.clone() else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "discord_error",
                    "Brak ogłoszenia do edycji. Wyślij nowe ogłoszenie.",
                );
            };
            let Ok(message_id_raw) = existing.message_id.parse::<u64>() else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "discord_error",
                    "Brak ogłoszenia do edycji. Wyślij nowe ogłoszenie.",
                );
            };
            let spec: Value = match serde_json::from_str(&spec_json) {
                Ok(value) => value,
                Err(_) => {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "invalid_spec",
                        "Nieprawidłowy JSON specyfikacji.",
                    );
                }
            };
            let mut panel = crate::commands::broadcast::render_spec_panel(
                &spec,
                &format!("Wysłano z panelu Pookie-chan · {actor}"),
                true,
            );
            let files = panel.take_files();
            let container = panel.into_container();
            let mut edit = serenity::all::EditMessage::new()
                .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
                .components(vec![serenity::all::CreateComponent::Container(container)]);
            if !files.is_empty() {
                let mut attachments = serenity::all::EditAttachments::new();
                for file in files {
                    attachments = attachments.add(file);
                }
                edit = edit.attachments(attachments);
            }
            if let Err(err) = channel_generic
                .edit_message(
                    &runtime.http,
                    serenity::all::MessageId::new(message_id_raw),
                    edit,
                )
                .await
            {
                return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
            }
            message_id = message_id_raw.to_string();
            state().broadcasts.write(|map| {
                if let Some(item) = map.get_mut(channel_id.trim()) {
                    item.spec = spec_json.clone();
                    item.text.clear();
                    item.panel = true;
                }
            });
            state().broadcasts.save();
            action = "message.edit";
        } else {
            match crate::commands::broadcast::publish_spec_announcement(
                &runtime.http,
                channel_generic,
                &spec_json,
                &actor,
            )
            .await
            {
                Ok(id) => message_id = id.get().to_string(),
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err);
                }
            }
            action = "message.publish";
        }
    } else {
        let panel = broadcast_panel(&text, &actor);
        if *method == Method::PATCH {
            let Some(existing) = existing.clone() else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "discord_error",
                    "Brak ogłoszenia do edycji. Wyślij nowe ogłoszenie.",
                );
            };
            let Ok(message_id_raw) = existing.message_id.parse::<u64>() else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "discord_error",
                    "Brak ogłoszenia do edycji. Wyślij nowe ogłoszenie.",
                );
            };
            let mut panel = panel;
            let files = panel.take_files();
            let container = panel.into_container();
            let mut edit = serenity::all::EditMessage::new()
                .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
                .components(vec![serenity::all::CreateComponent::Container(container)]);
            if !files.is_empty() {
                let mut attachments = serenity::all::EditAttachments::new();
                for file in files {
                    attachments = attachments.add(file);
                }
                edit = edit.attachments(attachments);
            }
            if let Err(err) = channel_generic
                .edit_message(
                    &runtime.http,
                    serenity::all::MessageId::new(message_id_raw),
                    edit,
                )
                .await
            {
                return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
            }
            message_id = message_id_raw.to_string();
            state().broadcasts.write(|map| {
                if let Some(item) = map.get_mut(channel_id.trim()) {
                    item.text = text.clone();
                    item.spec.clear();
                    item.panel = true;
                }
            });
            state().broadcasts.save();
            action = "message.edit";
        } else {
            let mut panel = panel;
            let files = panel.take_files();
            let message = serenity::all::CreateMessage::new()
                .flags(serenity::all::MessageFlags::IS_COMPONENTS_V2)
                .components(vec![serenity::all::CreateComponent::Container(
                    panel.into_container(),
                )])
                .files(files);
            match channel_generic.send_message(&runtime.http, message).await {
                Ok(sent) => {
                    message_id = sent.id.get().to_string();
                    state().broadcasts.write(|map| {
                        map.insert(
                            channel_id.trim().to_string(),
                            crate::models::Announcement {
                                message_id: message_id.clone(),
                                text: text.clone(),
                                spec: String::new(),
                                panel: true,
                            },
                        );
                    });
                    state().broadcasts.save();
                }
                Err(err) => {
                    return error(StatusCode::BAD_GATEWAY, "discord_error", &err.to_string());
                }
            }
            action = "message.publish";
        }
    }
    stores::audit_record(
        &guild_id,
        &ctx.member_id(),
        action,
        "messages",
        Some(channel_id.trim()),
        None,
        Some(&message_id),
        Some("success"),
        None,
    );
    ok(json!({ "ok": true, "messageId": message_id }))
}

// ------------------------------------------------------------------ release center

async fn release_api(
    session: &Session,
    parts: &[&str],
    method: &Method,
    query: &HashMap<String, String>,
    body: &Bytes,
) -> Response {
    let Some(ctx) = any_member(session).await else {
        return forbidden();
    };
    let manage = ctx.has(security::SYSTEM_MANAGE);
    if !ctx.has(security::SYSTEM_VIEW) {
        return forbidden();
    }
    let guild_id = ctx.guild_id();
    let actor_id = ctx.member_id();
    let actor_name = ctx.member_name();
    let section = parts.first().copied().unwrap_or("");
    match section {
        "overview" => {
            if *method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            let overview = match web_blocking(|| {
                let state_value = release::release_state();
                let last_run = release::release_latest_run();
                let latest_run = last_run
                    .as_ref()
                    .map(release::run_summary)
                    .unwrap_or_else(|| json!({}));
                let last_validation = state_value
                    .get("lastValidation")
                    .cloned()
                    .unwrap_or(Value::Null);
                let backups = release::backup_list();
                let deployments = release::deployment_history();
                let latest_backup = backups.first().cloned().unwrap_or(Value::Null);
                let latest_deployment = deployments.first().cloned().unwrap_or(Value::Null);
                json!({
                    "checklist": release::checklist(),
                    "audit": release::audit(),
                    "running": release::is_running(),
                    "latestRun": latest_run,
                    "lastValidation": last_validation,
                    "backups": backups.len(),
                    "latestBackup": latest_backup,
                    "deployments": deployments.len(),
                    "latestDeployment": latest_deployment,
                })
            })
            .await
            {
                Ok(value) => value,
                Err(resp) => return resp,
            };
            ok(overview)
        }
        "deployments" => {
            if *method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            ok(json!({
                "items": release::deployment_history(),
                "runtimeVersion": release::runtime_version(),
                "environment": crate::config_snapshot().deploy_env,
            }))
        }
        "audit" => {
            if *method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            ok(json!({ "items": release::audit() }))
        }
        "checklist" => {
            if *method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            let items = release::checklist();
            let ready = items.iter().all(|item| {
                item.get("status").and_then(Value::as_str) == Some("verified")
            });
            ok(json!({ "items": items, "ready": ready }))
        }
        "suites" => {
            if *method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            let last = release::release_latest_run();
            let mut statuses: HashMap<String, String> = HashMap::new();
            if let Some(last) = &last
                && let Some(suites) = last.get("suites").and_then(Value::as_array)
            {
                for suite in suites {
                    statuses.insert(
                        str_of(suite, "id", ""),
                        str_of(suite, "status", "not_tested"),
                    );
                }
            }
            let names = [
                ("core", "Rdzeń systemu"),
                ("modules", "Rejestr modułów"),
                ("storage", "Integralność storage"),
                ("permissions", "Uprawnienia bota"),
                ("scheduler", "Schedulery i automatyzacje"),
                ("config", "Walidacja konfiguracji"),
                ("backups", "Kopie zapasowe"),
                ("api", "Testy API"),
            ];
            let items: Vec<Value> = names
                .iter()
                .map(|(id, name)| {
                    json!({
                        "id": id,
                        "name": name,
                        "lastStatus": statuses.get(*id).cloned().unwrap_or_else(|| "not_tested".to_string()),
                    })
                })
                .collect();
            ok(json!({ "items": items, "running": release::is_running() }))
        }
        "tests" => {
            if parts.len() == 1 && *method == Method::GET {
                let limit = clamp_i64(q_int(query, "limit", 20), 1, 40) as usize;
                let runs = release::release_state()
                    .get("runs")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let items: Vec<Value> = runs
                    .iter()
                    .take(limit)
                    .map(release::run_summary)
                    .collect();
                return ok(json!({ "items": items, "running": release::is_running() }));
            }
            if parts.len() == 1 && *method == Method::POST {
                if !manage {
                    return forbidden();
                }
                let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
                let requested: Vec<String> = payload
                    .get("suites")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(string_value).collect())
                    .unwrap_or_default();
                let actor_for_run = actor_id.clone();
                let actor_name_for_run = actor_name.clone();
                let guild_for_run = guild_id.clone();
                let requested_for_run = requested.clone();
                let started = web_blocking(move || {
                    release::start_run(
                        requested_for_run,
                        &actor_for_run,
                        &actor_name_for_run,
                        &guild_for_run,
                    )
                })
                .await;
                let started = match started {
                    Ok(run) => run,
                    Err(resp) => return resp,
                };
                let Some(run) = started else {
                    return error(
                        StatusCode::CONFLICT,
                        "tests_running",
                        "Inny zestaw testów już trwa.",
                    );
                };
                stores::audit_record(
                    &guild_id,
                    &actor_id,
                    "release.tests.start",
                    "release",
                    Some(&str_of(&run, "id", "")),
                    None,
                    Some(&requested.join(",")),
                    Some("success"),
                    None,
                );
                return json_response(StatusCode::ACCEPTED, run);
            }
            if parts.len() >= 2 && parts[1] == "export" && *method == Method::GET {
                let run_id = parts.get(2).copied().unwrap_or("");
                let Some(run) = release::release_find_run(run_id) else {
                    return error(
                        StatusCode::NOT_FOUND,
                        "run_not_found",
                        "Nie znaleziono przebiegu.",
                    );
                };
                let filename = format!("release-test-{run_id}.json");
                return common::bytes_response(
                    StatusCode::OK,
                    "application/json; charset=utf-8",
                    serde_json::to_string_pretty(&run)
                        .unwrap_or_default()
                        .into_bytes(),
                    &[(
                        "Content-Disposition",
                        format!("attachment; filename=\"{filename}\""),
                    )],
                );
            }
            if parts.len() == 2 && *method == Method::GET {
                let Some(run) = release::release_find_run(parts[1]) else {
                    return error(
                        StatusCode::NOT_FOUND,
                        "run_not_found",
                        "Nie znaleziono przebiegu.",
                    );
                };
                return ok(run);
            }
            method_not_allowed(Some("GET, POST"))
        }
        "config" => {
            if *method == Method::GET {
                let validation = release::release_state()
                    .get("lastValidation")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                return ok(validation);
            }
            if *method != Method::POST {
                return method_not_allowed(Some("GET, POST"));
            }
            let actor_for_validate = actor_id.clone();
            let actor_name_for_validate = actor_name.clone();
            let guild_for_validate = guild_id.clone();
            let result = match web_blocking(move || {
                release::validate_and_record(
                    &actor_for_validate,
                    &actor_name_for_validate,
                    &guild_for_validate,
                )
            })
            .await
            {
                Ok(result) => result,
                Err(resp) => return resp,
            };
            stores::audit_record(
                &guild_id,
                &actor_id,
                "release.config.validate",
                "release",
                None,
                None,
                Some(&format!(
                    "critical={}",
                    result.get("critical").and_then(Value::as_i64).unwrap_or(0)
                )),
                Some("success"),
                None,
            );
            ok(result)
        }
        "backups" => {
            release_backups_api(&ctx, manage, parts, method, body).await
        }
        "history" => {
            if *method != Method::GET {
                return method_not_allowed(Some("GET"));
            }
            let state_value = release::release_state();
            let events = state_value
                .get("events")
                .cloned()
                .unwrap_or(json!([]));
            let runs: Vec<Value> = state_value
                .get("runs")
                .and_then(Value::as_array)
                .map(|runs| runs.iter().map(release::run_summary).collect())
                .unwrap_or_default();
            ok(json!({ "events": events, "runs": runs }))
        }
        _ => error(
            StatusCode::NOT_FOUND,
            "not_found",
            "Nie znaleziono endpointu Release Center.",
        ),
    }
}

async fn release_backups_api(
    ctx: &GuildContext,
    manage: bool,
    parts: &[&str],
    method: &Method,
    body: &Bytes,
) -> Response {
    let rest = &parts[1..];
    let guild_id = ctx.guild_id();
    let actor_id = ctx.member_id();
    let actor_name = ctx.member_name();
    if rest.is_empty() {
        if *method == Method::GET {
            let (items, settings) = match web_blocking(|| {
                (release::backup_list(), release::backup_settings())
            })
            .await
            {
                Ok(value) => value,
                Err(resp) => return resp,
            };
            return ok(json!({
                "items": items,
                "settings": settings,
            }));
        }
        if *method == Method::POST {
            if !manage {
                return forbidden();
            }
            let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
            let label = str_of(&payload, "label", "");
            let created = match web_blocking(move || release::backup_create(&label, false)).await {
                Ok(result) => result,
                Err(resp) => return resp,
            };
            let entry = match created {
                Ok(entry) => entry,
                Err(err) => {
                    return error(StatusCode::BAD_REQUEST, "backup_failed", &err);
                }
            };
            let entry_id = str_of(&entry, "id", "");
            let file_count = i64_of(&entry, "fileCount", 0);
            let bytes = i64_of(&entry, "bytes", 0);
            let actor_for_event = actor_id.clone();
            let actor_name_for_event = actor_name.clone();
            let event_entry_id = entry_id.clone();
            let event_detail = format!("{file_count} plik\u{00f3}w, {bytes} B.");
            let _ = web_blocking(move || {
                release::release_add_event(
                    "backup",
                    &format!("Utworzono kopie {event_entry_id}"),
                    &event_detail,
                    Some(&actor_for_event),
                    Some(&actor_name_for_event),
                );
                release::release_save();
            })
            .await;
            stores::audit_record(
                &guild_id,
                &actor_id,
                "release.backup.create",
                "release",
                Some(&entry_id),
                None,
                Some(&format!("files={file_count}")),
                Some("success"),
                None,
            );
            return json_response(StatusCode::CREATED, entry);
        }
        return method_not_allowed(Some("GET, POST"));
    }
    if rest.len() == 1 && rest[0] == "settings" {
        if *method == Method::GET {
            return ok(release::backup_settings());
        }
        if !manage {
            return forbidden();
        }
        if *method != Method::PATCH {
            return method_not_allowed(Some("GET, PATCH"));
        }
        let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
        let auto_enabled = !has(&payload, "autoEnabled") || bool_of(&payload, "autoEnabled", true);
        let interval_hours = i32_of(&payload, "intervalHours", 24);
        let retention = i32_of(&payload, "retention", 10);
        let actor_for_event = actor_id.clone();
        let actor_name_for_event = actor_name.clone();
        let settings = match web_blocking(move || {
            let settings =
                release::backup_settings_update(auto_enabled, interval_hours, retention);
            let detail = format!(
                "Auto: {}, co {} h, retention {}.",
                bool_of(&settings, "autoEnabled", true),
                i64_of(&settings, "intervalHours", 24),
                i64_of(&settings, "retention", 10)
            );
            release::release_add_event(
                "backup",
                "Zmieniono ustawienia kopii",
                &detail,
                Some(&actor_for_event),
                Some(&actor_name_for_event),
            );
            release::release_save();
            settings
        })
        .await
        {
            Ok(settings) => settings,
            Err(resp) => return resp,
        };
        return ok(settings);
    }
    if rest.len() >= 2 {
        let id = rest[0];
        let action = rest[1];
        if action == "preview" && *method == Method::GET {
            let backup_id = id.to_string();
            let items = match web_blocking(move || release::backup_preview(&backup_id)).await {
                Ok(items) => items,
                Err(resp) => return resp,
            };
            return ok(json!({ "items": items }));
        }
        if action == "verify" && *method == Method::POST {
            let backup_id = id.to_string();
            let verified = match web_blocking(move || release::backup_verify(&backup_id)).await {
                Ok(entry) => entry,
                Err(resp) => return resp,
            };
            let Some(entry) = verified else {
                return error(
                    StatusCode::NOT_FOUND,
                    "backup_not_found",
                    "Nie znaleziono kopii.",
                );
            };
            return ok(entry);
        }
        if action == "restore" && *method == Method::POST {
            if !manage {
                return forbidden();
            }
            let payload = parse_body_object(body).unwrap_or_else(|_| json!({}));
            if str_of(&payload, "confirm", "") != "PRZYWRÓĆ" {
                return error(
                    StatusCode::BAD_REQUEST,
                    "confirmation_required",
                    "Wpisz PRZYWRÓĆ, aby potwierdzić przywrócenie.",
                );
            }
            let files: Vec<String> = payload
                .get("files")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(string_value).collect())
                .unwrap_or_default();
            let backup_id = id.to_string();
            let restored_result = match web_blocking(move || {
                release::backup_restore(&backup_id, &files)
            })
            .await
            {
                Ok(result) => result,
                Err(resp) => return resp,
            };
            let (restored, safety_id) = match restored_result {
                Ok(result) => result,
                Err(err) => {
                    return error(StatusCode::BAD_REQUEST, "restore_failed", &err);
                }
            };
            release::release_add_event(
                "restore",
                &format!("Przywrócono dane z kopii {id}"),
                &format!("{}. Wymagany restart: tak.", restored.join(", ")),
                Some(&actor_id),
                Some(&actor_name),
            );
            let _ = web_blocking(release::release_save).await;
            stores::audit_record(
                &guild_id,
                &actor_id,
                "release.backup.restore",
                "release",
                Some(id),
                None,
                Some(&format!("files={}", restored.len())),
                Some("success"),
                None,
            );
            stores::notification_add(
                &guild_id,
                &actor_id,
                "release",
                "warning",
                "Przywrócono dane z kopii",
                &format!("Zmiany w plikach są aktywne po restarcie serwera. Kopia bezpieczeństwa: {safety_id}"),
                "Release Center",
                "/release",
                &format!("restore:{id}"),
                true,
            );
            stores::notification_save();
            return ok(json!({
                "restored": restored,
                "safetyBackupId": safety_id,
                "restartRequired": true,
            }));
        }
    }
    method_not_allowed(Some("GET, POST"))
}
