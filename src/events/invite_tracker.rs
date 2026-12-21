use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use chrono::{Local, Timelike};
use serenity::all::{
    ChannelId, Context, FullEvent, GuildId, RoleId, UserId,
};

use crate::core::{BoxFuture, EventRegistration};
use crate::state::state;
use crate::ui;
use crate::utils::interaction::{member_avatar, send_panel_to_channel};

static USES_CACHE: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
static TRACKING: AtomicBool = AtomicBool::new(true);
static WARNED: AtomicBool = AtomicBool::new(false);

fn uses_cache() -> &'static Mutex<HashMap<String, u64>> {
    USES_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn invite_key(guild_id: GuildId, code: &str) -> String {
    format!("{guild_id}:{code}")
}

fn parse_role(value: &str) -> Option<RoleId> {
    value.trim().parse::<u64>().ok().map(RoleId::new)
}

fn parse_channel(value: &str) -> Option<ChannelId> {
    value.trim().parse::<u64>().ok().map(ChannelId::new)
}

async fn refresh_guild(ctx: &Context, guild_id: GuildId) {
    match guild_id.invites(&ctx.http).await {
        Ok(invites) => {
            if let Ok(mut cache) = uses_cache().lock() {
                for invite in invites {
                    let code: &str = &invite.code;
                    let uses = invite
                        .metadata
                        .as_ref()
                        .map(|metadata| metadata.uses)
                        .unwrap_or(0);
                    cache.insert(invite_key(guild_id, code), uses);
                }
            }
        }
        Err(err) => {
            if !WARNED.swap(true, Ordering::SeqCst) {
                tracing::error!("[Invites] Nie można odświeżyć zaproszeń: {err}");
            }
        }
    }
}

async fn apply_reward(ctx: &Context, guild_id: GuildId, inviter_id: UserId, total: i32) {
    let settings = state().settings_shared();
    let threshold = settings.invite_reward_threshold.max(1);
    if settings.invite_reward_role.trim().is_empty() || total < threshold {
        return;
    }
    let Some(role_id) = parse_role(&settings.invite_reward_role) else {
        return;
    };
    let member = if let Some(guild) = ctx.cache.guild(guild_id) {
        guild.members.get(&inviter_id).cloned()
    } else {
        None
    };
    let member = match member {
        Some(member) => Some(member),
        None => ctx.http.get_member(guild_id, inviter_id).await.ok(),
    };
    let Some(member) = member else {
        return;
    };
    if member.roles.contains(&role_id) {
        return;
    }
    if let Err(err) = guild_id
        .add_member_role(&ctx.http, inviter_id, role_id, None)
        .await
    {
        tracing::error!("[Invites] Nie udało się nadać roli nagrody: {err}");
    }
}

async fn log_invite(
    ctx: &Context,
    invited_id: UserId,
    invited_avatar: String,
    invited_name: String,
    inviter_id: UserId,
    total: i32,
    code: &str,
) {
    let settings = state().settings_shared();
    let Some(channel_id) = parse_channel(&settings.invite_log_channel) else {
        return;
    };
    let subtitle = format!("`📨`〡Zaproszony przez <@{inviter_id}>");
    let panel = ui::success("Nowe zaproszenie")
        .header(invited_avatar, invited_name, Some(subtitle.as_str()))
        .field("`📊`〡Zaproszenia", format!("**{total}**"))
        .field("`🔗`〡Kod", format!("`{code}`"))
        .footer();
    let _ = invited_id;
    if let Err(err) = send_panel_to_channel(ctx, channel_id.into(), panel).await {
        tracing::error!("[Invites] Nie udało się wysłać logu zaproszenia: {err}");
    }
}

async fn attribute_join(ctx: &Context, guild_id: GuildId, invited: &serenity::all::Member) {
    let invites = match guild_id.invites(&ctx.http).await {
        Ok(invites) => invites,
        Err(err) => {
            if !WARNED.swap(true, Ordering::SeqCst) {
                TRACKING.store(false, Ordering::SeqCst);
                tracing::error!(
                    "[Invites] Nie mogę śledzić zaproszeń - bot potrzebuje uprawnienia 'Zarządzanie serwerem' (Manage Server): {err}"
                );
            }
            return;
        }
    };
    let mut used: Option<(String, Option<serenity::all::User>)> = None;
    if let Ok(mut cache) = uses_cache().lock() {
        for invite in invites {
            let code: &str = &invite.code;
            let key = invite_key(guild_id, code);
            let uses = invite
                .metadata
                .as_ref()
                .map(|metadata| metadata.uses)
                .unwrap_or(0);
            let previous = cache.get(&key).copied().unwrap_or(0);
            if uses > previous {
                used = Some((code.to_string(), invite.inviter.clone()));
            }
            cache.insert(key, uses);
        }
    }
    let Some((code, inviter)) = used else {
        return;
    };
    let Some(inviter) = inviter else {
        return;
    };
    if inviter.bot() {
        return;
    }
    let invited_id = invited.user.id;
    let inviter_id = inviter.id;
    let total = state().invites.write(|store| {
        let entry = store.users.entry(inviter_id.to_string()).or_default();
        entry.regular += 1;
        let total = entry.regular + entry.bonus;
        store
            .joined_via
            .insert(invited_id.to_string(), inviter_id.to_string());
        total
    });
    state().invites.save();

    let now = Local::now();
    let day = now.format("%Y-%m-%d").to_string();
    let hour = now.hour() as usize;
    state()
        .analytics
        .invite(&guild_id.to_string(), &inviter_id.to_string(), &day, hour);

    let settings = state().settings_shared();
    if settings.invite_xp > 0 {
        state()
            .levels
            .add_xp(&inviter_id.to_string(), true, settings.invite_xp);
        state().weekly.add_xp(&inviter_id.to_string(), settings.invite_xp);
    }
    apply_reward(ctx, guild_id, inviter_id, total).await;
    log_invite(
        ctx,
        invited_id,
        member_avatar(invited),
        invited.display_name().to_string(),
        inviter_id,
        total,
        &code,
    )
    .await;
}

pub struct InviteTrackerHandler;

impl crate::core::EventHandler for InviteTrackerHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[Ready, InviteCreate, InviteDelete, GuildMemberAddition, GuildMemberRemoval]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match event {
                FullEvent::Ready { data_about_bot, .. } => {
                    let ctx = ctx.clone();
                    let guild_ids: Vec<GuildId> =
                        data_about_bot.guilds.iter().map(|guild| guild.id).collect();
                    tokio::spawn(async move {
                        for guild_id in guild_ids {
                            refresh_guild(&ctx, guild_id).await;
                        }
                    });
                }
                FullEvent::InviteCreate { data, .. } => {
                    if let Some(guild_id) = data.guild_id {
                        let code: &str = &data.code;
                        if let Ok(mut cache) = uses_cache().lock() {
                            cache.insert(invite_key(guild_id, code), data.uses);
                        }
                    }
                }
                FullEvent::InviteDelete { data, .. } => {
                    if let Some(guild_id) = data.guild_id {
                        let code: &str = &data.code;
                        if let Ok(mut cache) = uses_cache().lock() {
                            cache.remove(&invite_key(guild_id, code));
                        }
                    }
                }
                FullEvent::GuildMemberAddition { new_member, .. } => {
                    if !TRACKING.load(Ordering::SeqCst) || new_member.user.bot() {
                        return;
                    }
                    attribute_join(ctx, new_member.guild_id, new_member).await;
                }
                FullEvent::GuildMemberRemoval { user, .. } => {
                    let joined = state()
                        .invites
                        .write(|store| store.joined_via.remove(&user.id.to_string()));
                    if let Some(inviter_id) = joined {
                        state().invites.write(|store| {
                            if let Some(entry) = store.users.get_mut(&inviter_id) {
                                entry.leaves += 1;
                                entry.regular = (entry.regular - 1).max(0);
                            }
                        });
                        state().invites.save();
                    }
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(InviteTrackerHandler) as Box<dyn crate::core::EventHandler>,
    }
}
