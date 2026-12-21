use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serenity::all::{
    Context, CreateAllowedMentions, CreateComponent, CreateMessage, EditMember, FullEvent,
    GenericChannelId, GuildId, Message, MessageFlags, Permissions, Timestamp,
};
use uuid::Uuid;

use crate::core::{BoxFuture, EventRegistration, EventHandler};
use crate::models::{AutoModIncident, AutoModRule, AutoModState};
use crate::state::state;
use crate::ui::Panel;

const MAX_INCIDENTS: usize = 300;

static SPAM: OnceLock<Mutex<HashMap<String, VecDeque<i64>>>> = OnceLock::new();

fn spam_map() -> &'static Mutex<HashMap<String, VecDeque<i64>>> {
    SPAM.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn default_threshold(kind: &str) -> i32 {
    match kind {
        "spam" => 5,
        "mentions" => 5,
        "links" => 3,
        "caps" => 70,
        "invites" => 1,
        _ => 1,
    }
}

pub fn normalize_automod_state(cfg: &mut AutoModState) {
    for rule in &mut cfg.rules {
        match rule.kind.as_str() {
            "words" => rule.kind = "banned_words".into(),
            "invite" => rule.kind = "invites".into(),
            "link" => rule.kind = "links".into(),
            _ => {}
        }
    }
    for kind in [
        "banned_words",
        "invites",
        "links",
        "mentions",
        "caps",
        "spam",
    ] {
        if !cfg
            .rules
            .iter()
            .any(|rule| rule.kind == kind)
        {
            cfg.rules.push(AutoModRule {
                kind: kind.to_string(),
                enabled: true,
                action: "delete".into(),
                threshold: default_threshold(kind),
                duration_seconds: 600,
            });
        }
    }
    cfg.rules.retain(|rule| !rule.kind.trim().is_empty());
    for rule in &mut cfg.rules {
        rule.threshold = rule.threshold.clamp(1, 1000);
        rule.duration_seconds = rule.duration_seconds.clamp(60, 86400);
    }
    if cfg.log_channel_id.is_empty() {
        // kept as empty string, matching Java normalize
    }
}

pub fn automod_state() -> AutoModState {
    state().automod.read(|data| {
        let mut normalized = data.clone();
        normalize_automod_state(&mut normalized);
        normalized
    })
}

pub fn update_automod_state(mut cfg: AutoModState) -> AutoModState {
    normalize_automod_state(&mut cfg);
    state().automod.write(|data| {
        *data = cfg.clone();
    });
    state().automod.save();
    cfg
}

fn rule_for(cfg: &AutoModState, kind: &str) -> AutoModRule {
    cfg.rules
        .iter()
        .find(|rule| rule.kind == kind)
        .cloned()
        .unwrap_or_else(|| AutoModRule {
            kind: kind.to_string(),
            enabled: true,
            action: "delete".into(),
            threshold: default_threshold(kind),
            duration_seconds: 600,
        })
}

fn mask_word(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= 2 {
        return "***".to_string();
    }
    format!("{}***{}", chars[0], chars[chars.len() - 1])
}

fn has_invite(content: &str) -> bool {
    let lower = content.to_lowercase();
    for needle in [
        "discord.gg/",
        "discord.com/invite/",
        "discordapp.com/invite/",
    ] {
        let mut offset = 0usize;
        while let Some(found) = lower[offset..].find(needle) {
            let index = offset + found + needle.len();
            if let Some(next) = lower[index..].chars().next()
                && (next.is_ascii_lowercase() || next.is_ascii_digit() || next == '-')
            {
                return true;
            }
            offset += found + needle.len();
            if offset >= lower.len() {
                break;
            }
        }
    }
    false
}

fn count_links(content: &str) -> i32 {
    let lower = content.to_lowercase();
    let mut count = 0i32;
    let mut index = 0usize;
    while index < lower.len() {
        let rest = &lower[index..];
        let prefix_len = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            if let Some(ch) = rest.chars().next() {
                index += ch.len_utf8();
                continue;
            }
            break;
        };
        let after_prefix = index + prefix_len;
        let mut end = after_prefix;
        let mut has_content = false;
        while end < lower.len() {
            let Some(ch) = lower[end..].chars().next() else {
                break;
            };
            if ch.is_whitespace() {
                break;
            }
            has_content = true;
            end += ch.len_utf8();
        }
        if has_content {
            count += 1;
            index = end;
        } else {
            if let Some(ch) = rest.chars().next() {
                index += ch.len_utf8();
            }
        }
    }
    count
}

fn detect(cfg: &AutoModState, guild_id: GuildId, user_id: &str, content: &str) -> Option<(AutoModRule, String)> {
    let lower = content.to_lowercase();
    for word in &cfg.banned_words {
        if word.trim().is_empty() {
            continue;
        }
        if lower.contains(&word.to_lowercase()) {
            return Some((
                rule_for(cfg, "banned_words"),
                format!("Zakazane słowo: {}", mask_word(word)),
            ));
        }
    }
    let invite_rule = rule_for(cfg, "invites");
    if invite_rule.enabled && has_invite(content) {
        return Some((invite_rule, "Zaproszenie Discord".to_string()));
    }
    let link_rule = rule_for(cfg, "links");
    let links = count_links(content);
    if link_rule.enabled && links > link_rule.threshold {
        return Some((link_rule, format!("Zbyt wiele linków: {links}")));
    }
    let mention_rule = rule_for(cfg, "mentions");
    let mentions = content.chars().filter(|ch| *ch == '@').count() as i32;
    if mention_rule.enabled && mentions > mention_rule.threshold {
        return Some((mention_rule, format!("Zbyt wiele wzmianek: {mentions}")));
    }
    let caps_rule = rule_for(cfg, "caps");
    let letters = content.chars().filter(|ch| ch.is_alphabetic()).count() as i32;
    let upper = content.chars().filter(|ch| ch.is_uppercase()).count() as i32;
    if caps_rule.enabled && letters >= 12 && upper * 100 / letters > caps_rule.threshold {
        return Some((
            caps_rule,
            format!("Zbyt wiele wielkich liter: {}%", upper * 100 / letters),
        ));
    }
    let spam_rule = rule_for(cfg, "spam");
    if spam_rule.enabled {
        let mut map = spam_map().lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 5000 {
            map.clear();
        }
        let key = format!("{guild_id}:{user_id}");
        let deque = map.entry(key).or_default();
        let now = now_millis();
        deque.push_back(now);
        while deque
            .front()
            .is_some_and(|time| now - *time > 10_000)
        {
            deque.pop_front();
        }
        if deque.len() as i32 > spam_rule.threshold {
            deque.clear();
            return Some((
                spam_rule.clone(),
                format!("Spam: {}+ wiadomości w 10 s", spam_rule.threshold),
            ));
        }
    }
    None
}

async fn send_log_panel(
    ctx: &Context,
    channel_id: GenericChannelId,
    panel: Panel,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)])
        .allowed_mentions(CreateAllowedMentions::new());
    if !files.is_empty() {
        message = message.files(files);
    }
    if let Err(err) = channel_id.send_message(&ctx.http, message).await {
        tracing::error!("[AutoMod] Log: {err}");
    }
}

async fn log_incident(ctx: &Context, cfg: &AutoModState, incident: &AutoModIncident) {
    let settings = state().settings_shared();
    let channel = crate::utils::helpers::first_non_blank(&[
        cfg.log_channel_id.as_str(),
        settings.mod_log_channel.as_str(),
    ]);
    let Some(channel_id) = crate::utils::helpers::parse_u64(&channel) else {
        return;
    };
    let panel = Panel::new("", 0xF0B232)
        .text(format!("## AutoMod: {}", incident.rule))
        .text(format!(
            "**Użytkownik:** <@{}>\n**Kanał:** <#{}>\n**Akcja:** {}\n**Powód:** {}",
            incident.user_id, incident.channel_id, incident.action, incident.detail
        ))
        .small(format!("Incident {}", incident.id));
    send_log_panel(ctx, GenericChannelId::new(channel_id), panel).await;
}

async fn enforce(
    ctx: &Context,
    message: &Message,
    guild_id: GuildId,
    cfg: &AutoModState,
    rule: AutoModRule,
    detail: String,
    member: Option<serenity::all::Member>,
) {
    if matches!(rule.action.as_str(), "delete" | "timeout" | "warn")
        && let Err(err) = ctx
            .http
            .delete_message(message.channel_id, message.id)
            .await
    {
        tracing::error!("[AutoMod] Nie udało się usunąć wiadomości: {err}");
    }
    if rule.action == "timeout" && member.is_some() {
        let guild = ctx.cache.guild(guild_id).as_deref().cloned();
        let target = member;
        if let (Some(guild), Some(target)) = (guild, target) {
            let self_id = ctx.cache.current_user().id;
            if crate::utils::helpers::can_interact_member(&guild, self_id, &target) {
                let seconds = rule.duration_seconds.max(60) as i64;
                if let Ok(until) =
                    Timestamp::from_unix_timestamp(chrono::Utc::now().timestamp() + seconds)
                {
                    let builder = EditMember::new()
                        .disable_communication_until(until)
                        .audit_log_reason(format!("AutoMod: {}", rule.kind));
                    if let Err(err) = guild_id
                        .edit_member(&ctx.http, message.author.id, builder)
                        .await
                    {
                        tracing::error!("[AutoMod] Timeout: {err}");
                    }
                }
            }
        }
    }
    let incident = AutoModIncident {
        id: Uuid::new_v4().to_string(),
        guild_id: guild_id.to_string(),
        user_id: message.author.id.to_string(),
        channel_id: message.channel_id.to_string(),
        rule: rule.kind.clone(),
        action: rule.action.clone(),
        detail,
        created_at: chrono::Utc::now().timestamp(),
    };
    state().automod.write(|automod| {
        automod.incidents.insert(0, incident.clone());
        if automod.incidents.len() > MAX_INCIDENTS {
            automod.incidents.truncate(MAX_INCIDENTS);
        }
    });
    let mut data = HashMap::new();
    data.insert("rule".to_string(), rule.kind.clone());
    data.insert("action".to_string(), rule.action.clone());
    let guild_key = guild_id.to_string();
    crate::events::workflows::trigger_event(
        "AUTOMOD_INCIDENT",
        guild_key.as_str(),
        incident.user_id.as_str(),
        Some(incident.channel_id.as_str()),
        data,
    );
    log_incident(ctx, cfg, &incident).await;
}

async fn handle_message(ctx: &Context, message: &Message) {
    let Some(guild_id) = message.guild_id else {
        return;
    };
    if message.author.bot() || message.webhook_id.is_some() {
        return;
    }
    let mut cfg = automod_state();
    normalize_automod_state(&mut cfg);
    if !cfg.enabled {
        return;
    }
    let channel_key = message.channel_id.to_string();
    if cfg.excluded_channels.iter().any(|id| id == &channel_key) {
        return;
    }
    let cached_member = ctx
        .cache
        .guild(guild_id)
        .and_then(|guild| guild.members.get(&message.author.id).cloned());
    let fallback_permissions = message.member.as_ref().and_then(|member| member.permissions);
    let fallback_roles: Vec<serenity::all::RoleId> = message
        .member
        .as_ref()
        .map(|member| member.roles.iter().copied().collect())
        .unwrap_or_default();
    let permissions: Option<Permissions> = if let Some(member) = &cached_member {
        ctx.cache
            .guild(guild_id)
            .map(|guild| guild.member_permissions(member))
    } else {
        fallback_permissions
    };
    let roles: Vec<serenity::all::RoleId> = cached_member
        .as_ref()
        .map(|member| member.roles.iter().copied().collect())
        .unwrap_or(fallback_roles);
    let has_member = cached_member.is_some() || message.member.is_some();
    if !has_member {
        return;
    }
    if let Some(perms) = permissions
        && (perms.manage_messages() || perms.administrator())
    {
        return;
    }
    if roles
        .iter()
        .any(|role| cfg.excluded_roles.iter().any(|id| id == &role.to_string()))
    {
        return;
    }
    let content = message.content.to_string();
    let user_id = message.author.id.to_string();
    let Some((rule, detail)) = detect(&cfg, guild_id, &user_id, &content) else {
        return;
    };
    let member = match cached_member {
        Some(member) => Some(member),
        None => ctx.http.get_member(guild_id, message.author.id).await.ok(),
    };
    enforce(ctx, message, guild_id, &cfg, rule, detail, member).await;
}

pub struct AutoModHandler;

impl EventHandler for AutoModHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Message]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let FullEvent::Message { new_message, .. } = event {
                handle_message(ctx, new_message).await;
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(AutoModHandler) as Box<dyn EventHandler>,
    }
}
