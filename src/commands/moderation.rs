use chrono::Utc;
use serenity::all::{
    ChannelId, CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    EditMember, GuildId, Member, Permissions, Timestamp, UserId,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::models::WarningEntry;
use crate::state::state;
use crate::ui::{self, Panel};
use crate::utils::interaction::{
    defer, edit_panel, has_permission, integer_option, reply_panel, send_panel_to_channel,
    string_option, user_option,
};

const MAX_TIMEOUT_MILLIS: i64 = 28 * 24 * 60 * 60 * 1000;

fn parse_channel(value: &str) -> Option<ChannelId> {
    value.trim().parse::<u64>().ok().map(ChannelId::new)
}

fn trim_reason(value: &str) -> String {
    let value = value.trim();
    if value.chars().count() <= 300 {
        return value.to_string();
    }
    let mut out: String = value.chars().take(299).collect();
    out.push('…');
    out
}

fn reason_option(command: &CommandInteraction) -> String {
    string_option(command, "powod")
        .map(|value| trim_reason(&value))
        .unwrap_or_default()
}

async fn fetch_member(ctx: &Context, guild_id: GuildId, user_id: UserId) -> Option<Member> {
    if let Some(guild) = ctx.cache.guild(guild_id)
        && let Some(member) = guild.members.get(&user_id) {
            return Some(member.clone());
        }
    ctx.http.get_member(guild_id, user_id).await.ok()
}

async fn fail_target(ctx: &Context, command: &CommandInteraction) {
    let panel = ui::error("Nie znaleziono użytkownika")
        .text("Upewnij się, że ta osoba jest na serwerze.")
        .footer();
    reply_panel(ctx, command, panel, true).await;
}

async fn deny(ctx: &Context, command: &CommandInteraction, message: &str) {
    let panel = ui::error("Akcja niemożliwa").text(message).footer();
    reply_panel(ctx, command, panel, true).await;
}

async fn fail_action(ctx: &Context, command: &CommandInteraction, error: impl std::fmt::Display) {
    let panel = fail_action_panel(error);
    reply_panel(ctx, command, panel, true).await;
}

async fn fail_action_edit(
    ctx: &Context,
    command: &CommandInteraction,
    error: impl std::fmt::Display,
) {
    let panel = fail_action_panel(error);
    edit_panel(ctx, command, panel).await;
}

fn fail_action_panel(error: impl std::fmt::Display) -> Panel {
    let text = error.to_string();
    let text = if text.trim().is_empty() {
        "Brak uprawnien bota.".to_string()
    } else {
        text
    };
    ui::error("Nie udalo sie wykonac akcji").text(text).footer()
}

async fn require(
    ctx: &Context,
    command: &CommandInteraction,
    permission: Permissions,
    name: &str,
) -> bool {
    if has_permission(command, permission) {
        return true;
    }
    let panel = ui::error("Brak uprawnień")
        .text(format!("Wymagane uprawnienie: `{name}`."))
        .footer();
    reply_panel(ctx, command, panel, true).await;
    false
}

async fn target_valid(
    ctx: &Context,
    command: &CommandInteraction,
    guild_id: GuildId,
    target: &Member,
    allow_bots: bool,
) -> bool {
    let bot_id = ctx.cache.current_user().id;
    let mut denial: Option<&'static str> = None;
    if target.user.id == bot_id {
        denial = Some("Nie mogę działać na samym sobie.");
    } else if target.user.bot() && !allow_bots {
        denial = Some("Boty nie podlegają tej komendzie.");
    } else if let Some(guild) = ctx.cache.guild(guild_id) {
        if target.user.id == guild.owner_id {
            denial = Some("Nie można działać na właścicielu serwera.");
        } else {
            let target_pos = guild
                .member_highest_role(target)
                .map(|role| role.position)
                .unwrap_or(0);
            if let Some(bot_member) = guild.members.get(&bot_id) {
                let bot_pos = guild
                    .member_highest_role(bot_member)
                    .map(|role| role.position)
                    .unwrap_or(0);
                if bot_pos <= target_pos {
                    denial = Some("Ta osoba ma rolę wyższą lub równą roli bota.");
                }
            }
            if denial.is_none()
                && let Some(moderator) = command.member.as_deref()
                    && moderator.user.id != guild.owner_id {
                        let mod_pos = guild
                            .member_highest_role(moderator)
                            .map(|role| role.position)
                            .unwrap_or(0);
                        if mod_pos <= target_pos {
                            denial = Some("Ta osoba ma wyższą rolę od Ciebie.");
                        }
                    }
        }
    }
    if let Some(message) = denial {
        deny(ctx, command, message).await;
        return false;
    }
    true
}

async fn resolve_target(
    ctx: &Context,
    command: &CommandInteraction,
    allow_bots: bool,
) -> Option<(GuildId, Member)> {
    let Some(guild_id) = command.guild_id else {
        let panel = ui::error("Brak serwera")
            .text("Ta komenda działa tylko na serwerze.")
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return None;
    };
    let Some(user) = user_option(command, "osoba") else {
        fail_target(ctx, command).await;
        return None;
    };
    let Some(member) = fetch_member(ctx, guild_id, user.id).await else {
        fail_target(ctx, command).await;
        return None;
    };
    if !target_valid(ctx, command, guild_id, &member, allow_bots).await {
        return None;
    }
    Some((guild_id, member))
}

async fn send_mod_log(ctx: &Context, panel: Panel) {
    let settings = state().settings_shared();
    let channel = if !settings.mod_log_channel.trim().is_empty() {
        settings.mod_log_channel.clone()
    } else {
        settings.log_channel.clone()
    };
    let Some(channel_id) = parse_channel(&channel) else {
        return;
    };
    if let Err(err) = send_panel_to_channel(ctx, channel_id.into(), panel).await {
        tracing::error!("[Moderation] Nie udalo sie wyslac logu: {err}");
    }
}

fn spawn_mod_log(ctx: &Context, panel: Panel) {
    let ctx = ctx.clone();
    tokio::spawn(async move {
        send_mod_log(&ctx, panel).await;
    });
}

fn parse_duration(input: &str) -> i64 {
    let cleaned: String = input
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut millis: i64 = 0;
    let mut number: i64 = 0;
    let mut has_number = false;
    for ch in cleaned.chars() {
        if let Some(digit) = ch.to_digit(10) {
            number = number.saturating_mul(10).saturating_add(digit as i64);
            has_number = true;
            continue;
        }
        if has_number {
            let unit = match ch {
                'd' => 24 * 60 * 60 * 1000,
                'h' => 60 * 60 * 1000,
                'm' => 60 * 1000,
                _ => 0,
            };
            if unit > 0 {
                millis = millis.saturating_add(number.saturating_mul(unit));
            }
        }
        number = 0;
        has_number = false;
    }
    if millis >= 60_000 { millis } else { 0 }
}

fn format_duration(millis: i64) -> String {
    let minutes = millis / 60_000;
    if minutes >= 1440 && minutes % 1440 == 0 {
        return format!("{} dni", minutes / 1440);
    }
    if minutes >= 60 {
        return format!("{} godz. {} min", minutes / 60, minutes % 60);
    }
    format!("{minutes} min")
}

fn permission_denied_panel(permission: &str) -> Panel {
    ui::error("Brak uprawnień")
        .text(format!("Wymagane uprawnienie: `{permission}`."))
        .footer()
}

pub struct WarnCommand;

impl SlashCommand for WarnCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ostrzez")
            .description("Dodaj ostrzeżenie użytkownikowi")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik do ostrzeżenia")
                    .required(true),
            )
            .add_option(CreateCommandOption::new(
                CommandOptionType::String,
                "powod",
                "Powód ostrzeżenia",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !require(ctx, command, Permissions::MODERATE_MEMBERS, "Moderowanie członków").await {
                return;
            }
            let Some((guild_id, target)) = resolve_target(ctx, command, false).await else {
                return;
            };
            let reason = reason_option(command);
            let moderator_id = command
                .member
                .as_ref()
                .map(|m| m.user.id)
                .unwrap_or(command.user.id);
            let target_id = target.user.id;
            let count = state().warnings.write(|map| {
                let list = map.entry(target_id.to_string()).or_default();
                if list.len() >= 1000 {
                    list.remove(0);
                }
                list.push(WarningEntry {
                    moderator: moderator_id.to_string(),
                    reason: reason.clone(),
                    at: Utc::now().timestamp(),
                });
                list.len()
            });
            state().warnings.save();
            let settings = state().settings_shared();
            let limit = settings.warn_limit.max(1);
            let limit_reached = count as i32 >= limit;
            let mut auto = false;
            let mut auto_failed = false;
            if limit_reached {
                if let Ok(until) = Timestamp::from_unix_timestamp(Utc::now().timestamp() + 600) {
                    defer(ctx, command, true).await;
                    let builder = EditMember::new()
                        .disable_communication_until(until)
                        .audit_log_reason(format!("Automatyczne wyciszenie: {count} ostrzeżeń"));
                    match guild_id.edit_member(&ctx.http, target_id, builder).await {
                        Ok(_) => auto = true,
                        Err(err) => {
                            auto_failed = true;
                            tracing::error!(
                                "[Moderation] Nie udalo sie automatycznie wyciszyc {target_id}: {err}"
                            );
                        }
                    }
                } else {
                    auto_failed = true;
                }
            }
            let reason_text = if reason.is_empty() {
                "`brak`".to_string()
            } else {
                reason.clone()
            };
            let log_panel = ui::warn("Ostrzeżenie")
                .field(
                    "`👤`〡Użytkownik",
                    format!("<@{target_id}> (`{target_id}`)"),
                )
                .field("`🛡️`〡Moderator", format!("<@{moderator_id}>"))
                .field("`📝`〡Powód", &reason_text)
                .field("`⚠️`〡Ostrzeżenia", format!("**{count}** / {limit}"))
                .footer();
            let panel = ui::success("Dodano ostrzeżenie")
                .field("`👤`〡Użytkownik", format!("<@{target_id}>"))
                .field("`📝`〡Powód", &reason_text)
                .field("`⚠️`〡Łącznie", format!("**{count}** / {limit}"))
                .text(if auto {
                    "-# Limit osiągnięty — użytkownik został automatycznie wyciszony na 10 minut."
                } else if auto_failed {
                    "-# Limit osiągnięty, ale automatyczne wyciszenie nie powiodło się."
                } else {
                    "-# Po przekroczeniu limitu bot wycisza automatycznie."
                })
                .footer();
            if limit_reached {
                edit_panel(ctx, command, panel).await;
            } else {
                reply_panel(ctx, command, panel, true).await;
            }
            spawn_mod_log(ctx, log_panel);
        })
    }
}

pub struct WarningsCommand;

impl SlashCommand for WarningsCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ostrzezenia")
            .description("Pokaż historię ostrzeżeń użytkownika")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik")
                    .required(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !require(ctx, command, Permissions::MODERATE_MEMBERS, "Moderowanie członków").await {
                return;
            }
            let Some(guild_id) = command.guild_id else {
                let panel = ui::error("Brak serwera")
                    .text("Ta komenda działa tylko na serwerze.")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            };
            let Some(user) = user_option(command, "osoba") else {
                fail_target(ctx, command).await;
                return;
            };
            if fetch_member(ctx, guild_id, user.id).await.is_none() {
                fail_target(ctx, command).await;
                return;
            }
            let list = state()
                .warnings
                .read(|map| map.get(&user.id.to_string()).cloned().unwrap_or_default());
            if list.is_empty() {
                let panel = ui::warn("Brak ostrzeżeń").text(format!(
                    "`👤`〡<@{}> nie ma żadnych ostrzeżeń.",
                    user.id
                ));
                reply_panel(ctx, command, panel.footer(), true).await;
                return;
            }
            let mut panel = ui::brand("Historia ostrzeżeń").text(format!(
                "`👤`〡<@{}> — **{}** ostrzeżeń",
                user.id,
                list.len()
            ));
            let start = list.len().saturating_sub(10);
            for index in (start..list.len()).rev() {
                let warning = &list[index];
                let moderator = if warning.moderator.trim().is_empty() {
                    "`?`".to_string()
                } else {
                    format!("<@{}>", warning.moderator)
                };
                let reason = if warning.reason.trim().is_empty() {
                    "`brak powodu`".to_string()
                } else {
                    warning.reason.clone()
                };
                panel = panel.field(
                    format!("`⚠️`〡#{} · <t:{}:R>", index + 1, warning.at),
                    format!("`🛡️` {moderator}\n{reason}"),
                );
            }
            reply_panel(ctx, command, panel.footer(), true).await;
        })
    }
}

pub struct TimeoutCommand;

impl SlashCommand for TimeoutCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wycisz")
            .description("Wycisz użytkownika na określony czas")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik")
                    .required(true),
            )
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "czas",
                    "Czas wyciszenia, np. 10m, 2h, 1d",
                )
                .required(true),
            )
            .add_option(CreateCommandOption::new(
                CommandOptionType::String,
                "powod",
                "Powód wyciszenia",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !require(ctx, command, Permissions::MODERATE_MEMBERS, "Moderowanie członków").await {
                return;
            }
            let Some((guild_id, target)) = resolve_target(ctx, command, false).await else {
                return;
            };
            let Some(time_input) = string_option(command, "czas") else {
                return;
            };
            let parsed = parse_duration(&time_input);
            if parsed <= 0 {
                let panel = ui::error("Nieprawidłowy czas")
                    .text("Przykłady: `10m`, `2h`, `1d` (maks. 28 dni).")
                    .footer();
                reply_panel(ctx, command, panel, true).await;
                return;
            }
            let millis = parsed.min(MAX_TIMEOUT_MILLIS);
            let reason = reason_option(command);
            let duration_text = format_duration(millis);
            let until_secs = Utc::now().timestamp() + (millis + 999) / 1000;
            let until = match Timestamp::from_unix_timestamp(until_secs) {
                Ok(value) => value,
                Err(err) => {
                    fail_action(ctx, command, err).await;
                    return;
                }
            };
            let reason_for_audit = if reason.is_empty() {
                "Timeout".to_string()
            } else {
                reason.clone()
            };
            let builder = EditMember::new()
                .disable_communication_until(until)
                .audit_log_reason(reason_for_audit);
            defer(ctx, command, true).await;
            match guild_id
                .edit_member(&ctx.http, target.user.id, builder)
                .await
            {
                Ok(_) => {
                    let moderator_id = command
                        .member
                        .as_ref()
                        .map(|m| m.user.id)
                        .unwrap_or(command.user.id);
                    let reason_text = if reason.is_empty() {
                        "`brak`".to_string()
                    } else {
                        reason.clone()
                    };
                    let log_panel = ui::warn("Wyciszenie (timeout)")
                        .field(
                            "`👤`〡Użytkownik",
                            format!("<@{}> (`{}`)", target.user.id, target.user.id),
                        )
                        .field("`🛡️`〡Moderator", format!("<@{moderator_id}>"))
                        .field("`⏳`〡Czas", &duration_text)
                        .field("`📝`〡Powód", &reason_text)
                        .footer();
                    let panel = ui::success("Użytkownik wyciszony")
                        .field("`👤`〡Użytkownik", format!("<@{}>", target.user.id))
                        .field("`⏳`〡Czas", &duration_text)
                        .field("`📝`〡Powód", &reason_text)
                        .footer();
                    edit_panel(ctx, command, panel).await;
                    spawn_mod_log(ctx, log_panel);
                }
                Err(err) => fail_action_edit(ctx, command, err).await,
            }
        })
    }
}

pub struct KickCommand;

impl SlashCommand for KickCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("wyrzuc")
            .description("Wyrzuć użytkownika z serwera")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik")
                    .required(true),
            )
            .add_option(CreateCommandOption::new(
                CommandOptionType::String,
                "powod",
                "Powód wyrzucenia",
            ))
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !require(ctx, command, Permissions::KICK_MEMBERS, "Wyrzucanie członków").await {
                return;
            }
            let Some((guild_id, target)) = resolve_target(ctx, command, true).await else {
                return;
            };
            let reason = reason_option(command);
            let reason_audit = if reason.is_empty() {
                "Kick".to_string()
            } else {
                reason.clone()
            };
            defer(ctx, command, true).await;
            match guild_id
                .kick(&ctx.http, target.user.id, Some(&reason_audit))
                .await
            {
                Ok(()) => {
                    let moderator_id = command
                        .member
                        .as_ref()
                        .map(|m| m.user.id)
                        .unwrap_or(command.user.id);
                    let reason_text = if reason.is_empty() {
                        "`brak`".to_string()
                    } else {
                        reason.clone()
                    };
                    let log_panel = ui::error("Wyrzucenie (kick)")
                        .field(
                            "`👤`〡Użytkownik",
                            format!("{} (`{}`)", target.user.name, target.user.id),
                        )
                        .field("`🛡️`〡Moderator", format!("<@{moderator_id}>"))
                        .field("`📝`〡Powód", &reason_text)
                        .footer();
                    let panel = ui::success("Użytkownik wyrzucony")
                        .field("`👤`〡Użytkownik", &target.user.name)
                        .field("`📝`〡Powód", &reason_text)
                        .footer();
                    edit_panel(ctx, command, panel).await;
                    spawn_mod_log(ctx, log_panel);
                }
                Err(err) => fail_action_edit(ctx, command, err).await,
            }
        })
    }
}

pub struct BanCommand;

impl SlashCommand for BanCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ban")
            .description("Zablokuj użytkownika na serwerze")
            .add_option(
                CreateCommandOption::new(CommandOptionType::User, "osoba", "Użytkownik")
                    .required(true),
            )
            .add_option(CreateCommandOption::new(
                CommandOptionType::String,
                "powod",
                "Powód bana",
            ))
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "usun_dni",
                    "Ile dni wiadomości usunąć (0-7)",
                )
                .min_int_value(0)
                .max_int_value(7),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !require(ctx, command, Permissions::BAN_MEMBERS, "Blokowanie członków").await {
                return;
            }
            let Some((guild_id, target)) = resolve_target(ctx, command, true).await else {
                return;
            };
            let reason = reason_option(command);
            let days = integer_option(command, "usun_dni")
                .unwrap_or(0)
                .clamp(0, 7);
            let delete_seconds = (days * 86_400) as u32;
            let reason_audit = if reason.is_empty() {
                "Ban".to_string()
            } else {
                reason.clone()
            };
            defer(ctx, command, true).await;
            match guild_id
                .ban(&ctx.http, target.user.id, delete_seconds, Some(&reason_audit))
                .await
            {
                Ok(()) => {
                    let moderator_id = command
                        .member
                        .as_ref()
                        .map(|m| m.user.id)
                        .unwrap_or(command.user.id);
                    let reason_text = if reason.is_empty() {
                        "`brak`".to_string()
                    } else {
                        reason.clone()
                    };
                    let log_panel = ui::error("Ban")
                        .field(
                            "`👤`〡Użytkownik",
                            format!("{} (`{}`)", target.user.name, target.user.id),
                        )
                        .field("`🛡️`〡Moderator", format!("<@{moderator_id}>"))
                        .field("`🗑️`〡Usunięto wiadomości", format!("`{days}` dni"))
                        .field("`📝`〡Powód", &reason_text)
                        .footer();
                    let panel = ui::success("Użytkownik zbanowany")
                        .field("`👤`〡Użytkownik", &target.user.name)
                        .field(
                            "`🗑️`〡Wiadomości",
                            format!("usunięto z `{days}` dni"),
                        )
                        .field("`📝`〡Powód", &reason_text)
                        .footer();
                    edit_panel(ctx, command, panel).await;
                    spawn_mod_log(ctx, log_panel);
                }
                Err(err) => fail_action_edit(ctx, command, err).await,
            }
        })
    }
}

#[allow(dead_code)]
fn _permission_panel(permission: &str) -> Panel {
    permission_denied_panel(permission)
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(WarnCommand) as Box<dyn SlashCommand>,
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(WarningsCommand) as Box<dyn SlashCommand>,
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(TimeoutCommand) as Box<dyn SlashCommand>,
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(KickCommand) as Box<dyn SlashCommand>,
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(BanCommand) as Box<dyn SlashCommand>,
    }
}
