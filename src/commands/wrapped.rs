use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use image::RgbaImage;
use serenity::all::{
    ChannelType, CommandInteraction, CommandOptionType, ComponentInteraction, Context,
    CreateAttachment, CreateCommand, CreateCommandOption, CreateComponent, CreateMessage,
    EditAttachments, EditInteractionResponse, GenericChannelId, GuildId, Member, Message,
    MessageFlags, User, UserId,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::storage::analytics::{AnalyticsPeriod, AnalyticsSnapshot};
use crate::ui::wrapped;
use crate::utils::interaction::{
    avatar_url, boolean_option, component_defer, component_reply_panel, defer, edit_panel,
    integer_option, is_admin, member_avatar, reply_panel, string_option, user_option, user_option_id,
};

const MAX_SESSIONS: usize = 32;
const SESSION_TTL_SECONDS: i64 = 900;

// ------------------------------------------------------------------ kolejka renderowania (statystyki)

static RENDER_ACTIVE: AtomicUsize = AtomicUsize::new(0);
static RENDER_PENDING: AtomicUsize = AtomicUsize::new(0);

fn dec_counter(counter: &AtomicUsize) {
    let _ = counter.try_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
        Some(value.saturating_sub(1))
    });
}

fn render_queue_counts() -> (usize, usize) {
    (RENDER_ACTIVE.load(Ordering::SeqCst), RENDER_PENDING.load(Ordering::SeqCst))
}

async fn render_card<F, R>(task: F) -> Option<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    RENDER_PENDING.fetch_add(1, Ordering::SeqCst);
    let ran = Arc::new(AtomicBool::new(false));
    let ran_inner = ran.clone();
    let result = crate::utils::runtime::render(move || {
        ran_inner.store(true, Ordering::SeqCst);
        dec_counter(&RENDER_PENDING);
        RENDER_ACTIVE.fetch_add(1, Ordering::SeqCst);
        struct ActiveGuard;
        impl Drop for ActiveGuard {
            fn drop(&mut self) {
                dec_counter(&RENDER_ACTIVE);
            }
        }
        let _guard = ActiveGuard;
        task()
    })
    .await;
    if !ran.load(Ordering::SeqCst) {
        dec_counter(&RENDER_PENDING);
    }
    result
}

// ------------------------------------------------------------------ sesje przyciskow

#[derive(Clone, Default)]
#[allow(dead_code)]
struct WrappedSession {
    owner: String,
    expires: i64,
    snapshot: AnalyticsSnapshot,
    previous: Option<AnalyticsSnapshot>,
    target_name: String,
    target_avatar: String,
    channel_names: HashMap<String, String>,
    user_names: HashMap<String, String>,
    member_avatars: HashMap<String, String>,
    guild_name: String,
    guild_icon_url: String,
    member_count: u64,
    card: Option<Vec<u8>>,
}

#[derive(Default)]
struct SessionStore {
    map: HashMap<u64, WrappedSession>,
    order: VecDeque<u64>,
}

fn wrapped_store() -> &'static Mutex<SessionStore> {
    static STORE: OnceLock<Mutex<SessionStore>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(SessionStore::default()))
}

fn server_store() -> &'static Mutex<SessionStore> {
    static STORE: OnceLock<Mutex<SessionStore>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(SessionStore::default()))
}

fn store_insert(store: &Mutex<SessionStore>, message_id: u64, session: WrappedSession) {
    if let Ok(mut guard) = store.lock() {
        if !guard.map.contains_key(&message_id) {
            guard.order.push_back(message_id);
        }
        guard.map.insert(message_id, session);
        while guard.map.len() > MAX_SESSIONS {
            if let Some(oldest) = guard.order.pop_front() {
                guard.map.remove(&oldest);
            } else {
                break;
            }
        }
    }
}

fn store_get(store: &Mutex<SessionStore>, message_id: u64) -> Option<WrappedSession> {
    let mut guard = store.lock().ok()?;
    let session = guard.map.get(&message_id).cloned()?;
    guard.order.retain(|id| *id != message_id);
    guard.order.push_back(message_id);
    Some(session)
}

// ------------------------------------------------------------------ pomocnicze

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn resolve_period(command: &CommandInteraction) -> AnalyticsPeriod {
    let okres = string_option(command, "okres");
    AnalyticsPeriod::resolve(
        okres.as_deref(),
        integer_option(command, "miesiac"),
        integer_option(command, "rok"),
    )
}

fn period_option() -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::String, "okres", "Wybierz okres statystyk")
        .add_string_choice("Dzisiaj", "today")
        .add_string_choice("Ten tydzień", "this_week")
        .add_string_choice("Poprzedni tydzień", "last_week")
        .add_string_choice("Ten miesiąc (domyślnie)", "this_month")
        .add_string_choice("Poprzedni miesiąc", "last_month")
        .add_string_choice("Ten rok", "this_year")
        .add_string_choice("Poprzedni rok", "last_year")
        .add_string_choice("Cały okres", "all")
}

struct TargetInfo {
    user_id: String,
    name: String,
    avatar: String,
}

struct GuildPanelData {
    guild_name: String,
    guild_icon_url: String,
    member_count: u64,
    channel_names: HashMap<String, String>,
    user_names: HashMap<String, String>,
    member_avatars: HashMap<String, String>,
}

fn collect_panel_data(
    ctx: &Context,
    guild_id: GuildId,
    snapshot: &AnalyticsSnapshot,
    viewer: Option<&Member>,
    viewer_is_admin: bool,
    settings: &crate::config::Settings,
) -> GuildPanelData {
    let self_avatar = {
        let me = ctx.cache.current_user();
        me.avatar_url().unwrap_or_else(|| me.default_avatar_url())
    };
    let mut data = GuildPanelData {
        guild_name: "Serwer".to_string(),
        guild_icon_url: self_avatar.clone(),
        member_count: 0,
        channel_names: HashMap::new(),
        user_names: HashMap::new(),
        member_avatars: HashMap::new(),
    };
    let Some(guild) = ctx.cache.guild(guild_id) else {
        return data;
    };
    data.guild_name = guild.name.to_string();
    data.guild_icon_url = guild.icon_url().unwrap_or(self_avatar);
    data.member_count = guild.member_count.get() as u64;

    for channel in snapshot
        .text_channels
        .iter()
        .chain(snapshot.voice_channels.iter())
    {
        if data.channel_names.contains_key(&channel.id) {
            continue;
        }
        let Some(guild_channel) = guild
            .channels()
            .find(|candidate| candidate.id().get().to_string() == channel.id)
        else {
            continue;
        };
        let Some(name) = guild_channel.name() else {
            continue;
        };
        let visible = if !settings.wrapped_exclude_private || viewer_is_admin {
            true
        } else if let Some(viewer) = viewer {
            guild.user_permissions_in(guild_channel, viewer).view_channel()
        } else {
            true
        };
        if visible {
            data.channel_names
                .insert(channel.id.clone(), format!("#{name}"));
        }
    }

    for user in &snapshot.users {
        let Ok(raw) = user.id.parse::<u64>() else {
            continue;
        };
        let uid = UserId::new(raw);
        if let Some(member) = guild.members.get(&uid) {
            data.user_names
                .insert(user.id.clone(), member.display_name().to_string());
            data.member_avatars
                .insert(user.id.clone(), member_avatar(member));
        }
    }
    data
}

fn resolve_self_target(member: &Member) -> TargetInfo {
    TargetInfo {
        user_id: member.user.id.get().to_string(),
        name: member.display_name().to_string(),
        avatar: member_avatar(member),
    }
}

fn resolve_target(ctx: &Context, command: &CommandInteraction, member: &Member, guild_id: GuildId) -> Result<TargetInfo, ()> {
    let Some(uid) = user_option_id(command, "uzytkownik") else {
        return Ok(resolve_self_target(member));
    };
    if uid == member.user.id {
        return Ok(resolve_self_target(member));
    }
    let resolved_user = command.data.resolved.users.get(&uid).cloned();
    let partial_member = command.data.resolved.members.get(&uid);
    let cached_member = ctx
        .cache
        .guild(guild_id)
        .and_then(|guild| guild.members.get(&uid).cloned());
    if partial_member.is_none() && cached_member.is_none() {
        return Err(());
    }
    let name = cached_member
        .as_ref()
        .map(|member| member.display_name().to_string())
        .or_else(|| {
            partial_member.and_then(|partial| partial.nick.as_ref().map(|nick| nick.to_string()))
        })
        .or_else(|| {
            resolved_user.as_ref().map(|user: &User| {
                user.global_name
                    .as_ref()
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| user.name.to_string())
            })
        })
        .unwrap_or_else(|| uid.get().to_string());
    let avatar = cached_member
        .as_ref()
        .map(member_avatar)
        .or_else(|| resolved_user.as_ref().map(avatar_url))
        .unwrap_or_default();
    Ok(TargetInfo {
        user_id: uid.get().to_string(),
        name,
        avatar,
    })
}

async fn edit_command_panel(
    ctx: &Context,
    command: &CommandInteraction,
    panel: crate::ui::Panel,
    attachment: Option<(&str, Vec<u8>)>,
) -> Option<Message> {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut attachments = EditAttachments::new();
    let mut has_attachments = false;
    for file in files {
        attachments = attachments.add(file);
        has_attachments = true;
    }
    if let Some((filename, data)) = attachment {
        attachments = attachments.add(CreateAttachment::bytes(data, filename.to_string()));
        has_attachments = true;
    }
    let mut edit = EditInteractionResponse::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if has_attachments {
        edit = edit.attachments(attachments);
    }
    match command.edit_response(&ctx.http, edit).await {
        Ok(message) => Some(message),
        Err(err) => {
            tracing::error!("[Wrapped] Nie udalo sie wyslac panelu: {err}");
            None
        }
    }
}

async fn edit_component_panel(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: crate::ui::Panel,
    attachment: Option<(&str, Vec<u8>)>,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut attachments = EditAttachments::new();
    let mut has_attachments = false;
    for file in files {
        attachments = attachments.add(file);
        has_attachments = true;
    }
    if let Some((filename, data)) = attachment {
        attachments = attachments.add(CreateAttachment::bytes(data, filename.to_string()));
        has_attachments = true;
    }
    let mut edit = EditInteractionResponse::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if has_attachments {
        edit = edit.attachments(attachments);
    }
    if let Err(err) = interaction.edit_response(&ctx.http, edit).await {
        tracing::error!("[Wrapped] Nie udalo sie zaktualizowac panelu: {err}");
    }
}

fn component_is_admin(interaction: &ComponentInteraction) -> bool {
    interaction
        .member
        .as_ref()
        .and_then(|member| member.permissions)
        .is_some_and(|permissions| permissions.contains(serenity::all::Permissions::ADMINISTRATOR))
}

fn clear_session_snapshot(session: &mut WrappedSession) {
    session.snapshot.users.clear();
    if let Some(previous) = session.previous.as_mut() {
        previous.users.clear();
    }
}

// ------------------------------------------------------------------ publikacja (scheduler / admin)

pub async fn publish_wrapped_period(
    ctx: &Context,
    guild_id: &str,
    period: &AnalyticsPeriod,
    channel_id: u64,
) -> Result<(), String> {
    let state = crate::state::state();
    let settings = crate::config_snapshot();
    let (snapshot, previous) = state
        .analytics
        .aggregate_with_previous(guild_id, period, None);
    let guild_num = guild_id
        .parse::<u64>()
        .ok()
        .map(GuildId::new);
    let panel_data = guild_num
        .map(|gid| collect_panel_data(ctx, gid, &snapshot, None, true, &settings))
        .unwrap_or_else(|| GuildPanelData {
            guild_name: "Serwer".to_string(),
            guild_icon_url: String::new(),
            member_count: 0,
            channel_names: HashMap::new(),
            user_names: HashMap::new(),
            member_avatars: HashMap::new(),
        });
    let panel = wrapped::published_server_panel(
        &panel_data.guild_name,
        &panel_data.guild_icon_url,
        &snapshot,
        previous.as_ref(),
        &panel_data.user_names,
        &panel_data.member_avatars,
    );
    let mut panel = panel;
    let files = panel.take_files();
    let message = CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(panel.into_container())])
        .files(files);
    let sent = GenericChannelId::new(channel_id)
        .send_message(&ctx.http, message)
        .await
        .map_err(|err| err.to_string())?;
    state
        .analytics
        .mark_published(guild_id, &period.key, &sent.id.get().to_string());
    state.analytics.save();
    Ok(())
}

// ------------------------------------------------------------------ /wrapped

struct WrappedCommand;

impl SlashCommand for WrappedCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wrapped")
            .description("Silly Wrapped — podsumowanie aktywności użytkownika")
            .add_option(CreateCommandOption::new(
                CommandOptionType::User,
                "uzytkownik",
                "Kogo podsumować (domyślnie Ty)",
            ))
            .add_option(period_option())
            .add_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "miesiac",
                "Wybrany miesiąc (1-12)",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "rok",
                "Wybrany rok",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                "prywatnosc",
                "Ukryj lub pokaz swoje publiczne podsumowania",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let Some(member) = command.member.as_deref() else {
                return;
            };
            if let Some(hidden) = boolean_option(command, "prywatnosc") {
                let settings = crate::config_snapshot();
                if !settings.wrapped_allow_opt_out {
                    reply_panel(
                        ctx,
                        command,
                        crate::ui::warn("Zmiana prywatności jest wyłączona."),
                        true,
                    )
                    .await;
                    return;
                }
                let user_id = member.user.id.get().to_string();
                let state = crate::state::state();
                state.analytics.set_opted_out(&user_id, hidden);
                state.analytics.save();
                let panel = crate::ui::success(if hidden {
                    "Ukryto podsumowania"
                } else {
                    "Podsumowania widoczne"
                })
                .text(if hidden {
                    "Inni użytkownicy nie zobaczą Twojego Wrapped."
                } else {
                    "Inni użytkownicy mogą ponownie zobaczyć Twój Wrapped."
                });
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let target = match resolve_target(ctx, command, member, guild_id) {
                Ok(target) => target,
                Err(()) => {
                    let panel = crate::ui::error("Nie znaleziono użytkownika")
                        .text("Upewnij się, że osoba jest na tym serwerze.");
                    reply_panel(ctx, command, panel, true).await;
                    return;
                }
            };
            let settings = crate::config_snapshot();
            let state = crate::state::state();
            let is_other = target.user_id != member.user.id.get().to_string();
            let admin = is_admin(command);
            if is_other && !settings.wrapped_allow_other_user && !admin {
                reply_panel(
                    ctx,
                    command,
                    crate::ui::error("Podsumowania innych osób są wyłączone."),
                    true,
                )
                .await;
                return;
            }
            if is_other && state.analytics.is_opted_out(&target.user_id) && !admin {
                reply_panel(
                    ctx,
                    command,
                    crate::ui::warn("Ta osoba ukryła swoje podsumowania."),
                    true,
                )
                .await;
                return;
            }
            let period = resolve_period(command);
            let guild_key = guild_id.get().to_string();
            defer(ctx, command, false).await;

            let (snapshot, previous) =
                state
                    .analytics
                    .aggregate_with_previous(&guild_key, &period, Some(&target.user_id));
            let panel_data = collect_panel_data(
                ctx,
                guild_id,
                &snapshot,
                Some(member),
                admin,
                &settings,
            );
            let expires = now_secs() + SESSION_TTL_SECONDS;
            let owner = member.user.id.get().to_string();
            let panel = wrapped::user_panel(
                &snapshot,
                previous.as_ref(),
                &target.name,
                &target.avatar,
                &owner,
                expires,
                "summary",
                &panel_data.channel_names,
                &panel_data.member_avatars,
            );
            if let Some(message) = edit_command_panel(ctx, command, panel, None).await {
                let mut session = WrappedSession {
                    owner,
                    expires,
                    snapshot,
                    previous,
                    target_name: target.name,
                    target_avatar: target.avatar,
                    channel_names: panel_data.channel_names,
                    user_names: panel_data.user_names,
                    member_avatars: panel_data.member_avatars,
                    guild_name: panel_data.guild_name,
                    guild_icon_url: panel_data.guild_icon_url,
                    member_count: panel_data.member_count,
                    card: None,
                };
                clear_session_snapshot(&mut session);
                store_insert(wrapped_store(), message.id.get(), session);
            }
        })
    }
}

// ------------------------------------------------------------------ /serverstats

struct ServerStatsCommand;

impl SlashCommand for ServerStatsCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("statystyki-aktywnosci")
            .description("Pokaż statystyki aktywności całego serwera")
            .add_option(period_option())
            .add_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "miesiac",
                "Wybrany miesiąc (1-12)",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "rok",
                "Wybrany rok",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let Some(member) = command.member.as_deref() else {
                return;
            };
            let settings = crate::config_snapshot();
            let state = crate::state::state();
            let period = resolve_period(command);
            let guild_key = guild_id.get().to_string();
            defer(ctx, command, false).await;

            let (snapshot, previous) =
                state
                    .analytics
                    .aggregate_with_previous(&guild_key, &period, None);
            let admin = is_admin(command);
            let panel_data = collect_panel_data(
                ctx,
                guild_id,
                &snapshot,
                Some(member),
                admin,
                &settings,
            );
            let top_users: Vec<_> = snapshot.top_xp.iter().take(3).cloned().collect();
            let top_names: Vec<String> = top_users
                .iter()
                .map(|user| {
                    panel_data
                        .user_names
                        .get(&user.id)
                        .cloned()
                        .unwrap_or_else(|| format!("<@{}>", user.id))
                })
                .collect();
            let icon = crate::utils::images::load_avatar(&panel_data.guild_icon_url).await;
            let mut avatars: Vec<Option<Arc<RgbaImage>>> = Vec::with_capacity(top_users.len());
            for user in &top_users {
                let avatar = match panel_data.member_avatars.get(&user.id) {
                    Some(url) => crate::utils::images::load_avatar(url).await,
                    None => None,
                };
                avatars.push(avatar);
            }
            let guild_name_for_card = panel_data.guild_name.clone();
            let snapshot_for_card = snapshot.clone();
            let previous_for_card = previous.clone();
            let top_users_for_card = top_users.clone();
            let top_names_for_card = top_names.clone();
            let avatars_for_card = avatars.clone();
            let card = render_card(move || {
                wrapped::render_server_card(
                    &guild_name_for_card,
                    icon.as_ref(),
                    &snapshot_for_card,
                    previous_for_card.as_ref(),
                    &top_users_for_card,
                    &top_names_for_card,
                    &avatars_for_card,
                )
            })
            .await;
            let expires = now_secs() + SESSION_TTL_SECONDS;
            let owner = member.user.id.get().to_string();
            let panel = wrapped::server_panel(
                &snapshot,
                previous.as_ref(),
                &owner,
                expires,
                "summary",
                &panel_data.guild_name,
                &panel_data.guild_icon_url,
                panel_data.member_count,
                &panel_data.channel_names,
                &panel_data.user_names,
                &panel_data.member_avatars,
            );
            let attachment = card
                .as_ref()
                .map(|bytes| ("server-wrapped.png", bytes.clone()));
            if let Some(message) = edit_command_panel(ctx, command, panel, attachment).await {
                let mut session = WrappedSession {
                    owner,
                    expires,
                    snapshot,
                    previous,
                    target_name: String::new(),
                    target_avatar: String::new(),
                    channel_names: panel_data.channel_names,
                    user_names: panel_data.user_names,
                    member_avatars: panel_data.member_avatars,
                    guild_name: panel_data.guild_name,
                    guild_icon_url: panel_data.guild_icon_url,
                    member_count: panel_data.member_count,
                    card,
                };
                clear_session_snapshot(&mut session);
                store_insert(server_store(), message.id.get(), session);
            }
        })
    }
}

// ------------------------------------------------------------------ przyciski

struct WrappedButtons;

impl ButtonHandler for WrappedButtons {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.clone();
            let parts: Vec<&str> = id.split(':').collect();
            if parts.len() < 4 {
                return;
            }
            let owner = parts[1].to_string();
            let Ok(expires) = parts[2].parse::<i64>() else {
                return;
            };
            let session = store_get(wrapped_store(), interaction.message.id.get());
            if session.is_none() || expires < now_secs() {
                let panel = crate::ui::warn("Sesja Wrapped wygasła")
                    .text("Uruchom `/wrapped` ponownie.");
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            let is_owner = interaction.user.id.get().to_string() == owner;
            if !is_owner && !component_is_admin(interaction) {
                component_reply_panel(
                    ctx,
                    interaction,
                    crate::ui::error("Ta wiadomość należy do innej osoby."),
                    true,
                )
                .await;
                return;
            }
            let session = session.unwrap_or_default();
            let tab = parts[3].to_string();
            component_defer(ctx, interaction).await;
            let panel = wrapped::user_panel(
                &session.snapshot,
                session.previous.as_ref(),
                &session.target_name,
                &session.target_avatar,
                &owner,
                expires,
                &tab,
                &session.channel_names,
                &session.member_avatars,
            );
            let attachment = session
                .card
                .as_ref()
                .map(|bytes| ("wrapped.png", bytes.clone()));
            edit_component_panel(ctx, interaction, panel, attachment).await;
        })
    }
}

struct ServerStatsButtons;

impl ButtonHandler for ServerStatsButtons {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.clone();
            let parts: Vec<&str> = id.split(':').collect();
            if parts.len() < 4 {
                return;
            }
            let owner = parts[1].to_string();
            let Ok(expires) = parts[2].parse::<i64>() else {
                return;
            };
            let session = store_get(server_store(), interaction.message.id.get());
            if session.is_none() || expires < now_secs() {
                let panel = crate::ui::warn("Sesja statystyk wygasła")
                    .text("Uruchom `/statystyki-aktywnosci` ponownie.");
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }
            let is_owner = interaction.user.id.get().to_string() == owner;
            if !is_owner && !component_is_admin(interaction) {
                component_reply_panel(
                    ctx,
                    interaction,
                    crate::ui::error("Ta wiadomość należy do innej osoby."),
                    true,
                )
                .await;
                return;
            }
            let session = session.unwrap_or_default();
            let tab = parts[3].to_string();
            component_defer(ctx, interaction).await;
            let panel = wrapped::server_panel(
                &session.snapshot,
                session.previous.as_ref(),
                &owner,
                expires,
                &tab,
                &session.guild_name,
                &session.guild_icon_url,
                session.member_count,
                &session.channel_names,
                &session.user_names,
                &session.member_avatars,
            );
            let attachment = session
                .card
                .as_ref()
                .map(|bytes| ("server-wrapped.png", bytes.clone()));
            edit_component_panel(ctx, interaction, panel, attachment).await;
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "wrapped:", create: || Box::new(WrappedButtons) }
}
inventory::submit! {
    ButtonRegistration { key: "serverstats:", create: || Box::new(ServerStatsButtons) }
}

// ------------------------------------------------------------------ /wrappedadmin

struct WrappedAdminCommand;

fn on_off(value: bool) -> &'static str {
    if value { "`✓`" } else { "`✗`" }
}

impl SlashCommand for WrappedAdminCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wrapped-admin")
            .description("Panel zarządzania systemem Silly Wrapped")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "akcja", "Wybierz akcję administracyjną")
                    .required(true)
                    .add_string_choice("Status", "status")
                    .add_string_choice("Podgląd", "preview")
                    .add_string_choice("Publikuj", "publish")
                    .add_string_choice("Przeładuj konfigurację", "reload")
                    .add_string_choice("Zapisz dane", "save")
                    .add_string_choice("Diagnostyka", "diagnostics")
                    .add_string_choice("Usuń dane użytkownika", "delete"),
            )
            .add_option(period_option())
            .add_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "miesiac",
                "Wybrany miesiąc (1-12)",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::Integer,
                "rok",
                "Wybrany rok",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::User,
                "uzytkownik",
                "Użytkownik do usunięcia danych",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                "potwierdz",
                "Potwierdź ponowną publikację",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            let Some(member) = command.member.as_deref() else {
                return;
            };
            if !is_admin(command) {
                reply_panel(
                    ctx,
                    command,
                    crate::ui::error("Brak uprawnień."),
                    true,
                )
                .await;
                return;
            }
            let Some(action) = string_option(command, "akcja") else {
                return;
            };
            let settings = crate::config_snapshot();
            let state = crate::state::state();
            let guild_key = guild_id.get().to_string();
            match action.as_str() {
                "status" => {
                    let (active, pending) = render_queue_counts();
                    let started = state.analytics.tracking_start();
                    let panel = crate::ui::brand("Silly Wrapped · status")
                        .field(
                            "`⚙️`〡System",
                            if settings.wrapped_enabled { "włączony" } else { "wyłączony" },
                        )
                        .field(
                            "`📢`〡Kanał",
                            if settings.wrapped_channel.trim().is_empty() {
                                "`nie ustawiono`".to_string()
                            } else {
                                format!("<#{}>", settings.wrapped_channel)
                            },
                        )
                        .field(
                            "`📊`〡Dane od",
                            if started.trim().is_empty() {
                                "brak danych".to_string()
                            } else {
                                started
                            },
                        )
                        .field(
                            "`💬`〡Tracking",
                            format!(
                                "wiadomości {} · voice {} · reakcje {}",
                                on_off(settings.wrapped_track_messages),
                                on_off(settings.wrapped_track_voice),
                                on_off(settings.wrapped_track_reactions)
                            ),
                        )
                        .field(
                            "`🖼️`〡Render",
                            format!("aktywne **{active}** · kolejka **{pending}**"),
                        )
                        .field(
                            "`🗓️`〡Harmonogram",
                            format!(
                                "tydzień {} · miesiąc {} · rok {}",
                                on_off(settings.wrapped_weekly_enabled),
                                on_off(settings.wrapped_monthly_enabled),
                                on_off(settings.wrapped_yearly_enabled)
                            ),
                        )
                        .footer();
                    reply_panel(ctx, command, panel, true).await;
                }
                "preview" => {
                    let period = resolve_period(command);
                    defer(ctx, command, true).await;
                    let (snapshot, previous) =
                        state
                            .analytics
                            .aggregate_with_previous(&guild_key, &period, None);
                    let panel_data = collect_panel_data(
                        ctx,
                        guild_id,
                        &snapshot,
                        Some(member),
                        is_admin(command),
                        &settings,
                    );
                    let panel = wrapped::published_server_panel(
                        &panel_data.guild_name,
                        &panel_data.guild_icon_url,
                        &snapshot,
                        previous.as_ref(),
                        &panel_data.user_names,
                        &panel_data.member_avatars,
                    );
                    edit_panel(ctx, command, panel).await;
                }
                "publish" => {
                    if !settings.wrapped_enabled {
                        reply_panel(
                            ctx,
                            command,
                            crate::ui::warn("Silly Wrapped jest wyłączony."),
                            true,
                        )
                        .await;
                        return;
                    }
                    let Ok(channel_num) = settings.wrapped_channel.parse::<u64>() else {
                        reply_panel(
                            ctx,
                            command,
                            crate::ui::error("Kanał Wrapped nie jest ustawiony lub nie istnieje."),
                            true,
                        )
                        .await;
                        return;
                    };
                    let channel_ok = ctx.cache.guild(guild_id).is_some_and(|guild| {
                        guild.channels().any(|channel| {
                            channel.id().get() == channel_num
                                && !matches!(
                                    channel.kind(),
                                    ChannelType::Voice | ChannelType::Category | ChannelType::Stage
                                )
                        })
                    });
                    if !channel_ok {
                        reply_panel(
                            ctx,
                            command,
                            crate::ui::error("Kanał Wrapped nie jest ustawiony lub nie istnieje."),
                            true,
                        )
                        .await;
                        return;
                    }
                    let period = resolve_period(command);
                    let existing = state.analytics.published_message(&guild_key, &period.key);
                    let confirm = boolean_option(command, "potwierdz").unwrap_or(false);
                    if existing.is_some() && !confirm {
                        let panel = crate::ui::warn("Ten okres został już opublikowany")
                            .text("Użyj `potwierdz: true`, jeśli chcesz opublikować ponownie.");
                        reply_panel(ctx, command, panel, true).await;
                        return;
                    }
                    defer(ctx, command, true).await;
                    let ctx_clone = ctx.clone();
                    let guild_for_task = guild_key.clone();
                    let period_for_task = period.clone();
                    tokio::spawn(async move {
                        if let Err(err) = publish_wrapped_period(
                            &ctx_clone,
                            &guild_for_task,
                            &period_for_task,
                            channel_num,
                        )
                        .await
                        {
                            tracing::error!("[Wrapped] Nie udało się opublikować Wrapped: {err}");
                        }
                    });
                    let panel = crate::ui::success("Publikacja uruchomiona").text(format!(
                        "Podsumowanie `{}` jest generowane.",
                        period.label
                    ));
                    edit_panel(ctx, command, panel).await;
                }
                "reload" => {
                    state.reload_settings();
                    reply_panel(
                        ctx,
                        command,
                        crate::ui::success("Konfiguracja Wrapped przeładowana."),
                        true,
                    )
                    .await;
                }
                "save" => {
                    state.analytics.save();
                    reply_panel(
                        ctx,
                        command,
                        crate::ui::success("Dane analityczne zapisane."),
                        true,
                    )
                    .await;
                }
                "diagnostics" => {
                    let (active, pending) = render_queue_counts();
                    let started = state.analytics.tracking_start();
                    let panel = crate::ui::brand("Silly Wrapped · diagnostyka")
                        .field(
                            "`🖼️`〡Render",
                            format!("aktywne **{active}** · kolejka **{pending}**"),
                        )
                        .field(
                            "`📊`〡Start danych",
                            if started.trim().is_empty() {
                                "brak".to_string()
                            } else {
                                started
                            },
                        )
                        .field(
                            "`⏱️`〡Interwał zapisu",
                            format!("`{} s`", settings.wrapped_save_interval),
                        )
                        .field(
                            "`🧹`〡Retencja dzienna",
                            format!("`{} dni`", settings.wrapped_daily_retention),
                        )
                        .field(
                            "`🧹`〡Retencja godzinowa",
                            format!("`{} dni`", settings.wrapped_hourly_retention),
                        )
                        .field(
                            "`🔒`〡Prywatność",
                            format!(
                                "inne osoby {} · opt-out {}",
                                on_off(settings.wrapped_allow_other_user),
                                on_off(settings.wrapped_allow_opt_out)
                            ),
                        )
                        .footer();
                    reply_panel(ctx, command, panel, true).await;
                }
                "delete" => {
                    let Some(user) = user_option(command, "uzytkownik") else {
                        reply_panel(
                            ctx,
                            command,
                            crate::ui::error("Podaj użytkownika."),
                            true,
                        )
                        .await;
                        return;
                    };
                    let user_key = user.id.get().to_string();
                    state.analytics.delete_user(&guild_key, &user_key);
                    state.analytics.save();
                    let panel = crate::ui::success("Dane analityczne usunięte").text(format!(
                        "Usunięto indywidualne agregaty użytkownika <@{}>. Poziomy i inne systemy pozostały bez zmian.",
                        user.id
                    ));
                    reply_panel(ctx, command, panel, true).await;
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(WrappedCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(ServerStatsCommand) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(WrappedAdminCommand) }
}
