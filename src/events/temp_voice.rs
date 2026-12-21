use std::time::Duration;

use chrono::{Local, Timelike};
use serenity::all::{
    ChannelId, ChannelType, Context, CreateChannel, FullEvent, GuildId, Member,
    PermissionOverwrite, PermissionOverwriteType, Permissions,
};

use crate::core::{BoxFuture, EventRegistration};
use crate::state::state;

fn parse_channel(value: &str) -> Option<ChannelId> {
    value.trim().parse::<u64>().ok().map(ChannelId::new)
}

fn sanitize_name(name: &str) -> String {
    if name.chars().count() > 95 {
        name.chars().take(95).collect()
    } else {
        name.to_string()
    }
}

fn is_temp_channel(channel_id: ChannelId) -> bool {
    let raw = channel_id.get() as i64;
    state().temp_voice.read(|list| list.contains(&raw))
}

fn forget_temp_channel(channel_id: ChannelId) {
    let raw = channel_id.get() as i64;
    state().temp_voice.write(|list| list.retain(|id| *id != raw));
    state().temp_voice.save();
}

async fn create_temp_channel(ctx: &Context, guild_id: GuildId, hub: ChannelId, member: &Member) {
    let category = ctx
        .cache
        .guild(guild_id)
        .and_then(|guild| guild.viewable_channels.get(&hub).and_then(|channel| channel.parent_id));
    let name = sanitize_name(&format!("🔊 {}", member.display_name()));
    let allow_everyone = Permissions::VIEW_CHANNEL | Permissions::CONNECT;
    let allow_creator = Permissions::VIEW_CHANNEL
        | Permissions::CONNECT
        | Permissions::SPEAK
        | Permissions::STREAM
        | Permissions::MANAGE_CHANNELS
        | Permissions::MOVE_MEMBERS
        | Permissions::MUTE_MEMBERS
        | Permissions::DEAFEN_MEMBERS
        | Permissions::PRIORITY_SPEAKER;
    let overwrites = vec![
        PermissionOverwrite {
            allow: allow_everyone,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
        },
        PermissionOverwrite {
            allow: allow_creator,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(member.user.id),
        },
    ];
    let mut builder = CreateChannel::new(name)
        .kind(ChannelType::Voice)
        .permissions(overwrites);
    if let Some(category_id) = category {
        builder = builder.category(category_id);
    }
    match guild_id.create_channel(&ctx.http, builder).await {
        Ok(channel) => {
            let channel_id = channel.id;
            let raw = channel_id.get() as i64;
            state().temp_voice.write(|list| {
                if !list.contains(&raw) {
                    list.push(raw);
                }
            });
            state().temp_voice.save();
            let now = Local::now();
            state().analytics.temp_voice(
                &guild_id.to_string(),
                &now.format("%Y-%m-%d").to_string(),
                now.hour() as usize,
            );
            if let Err(err) = guild_id
                .move_member(&ctx.http, member.user.id, channel_id)
                .await
            {
                tracing::error!(
                    "[TempVoice] Nie udało się przenieść do kanału tymczasowego: {err}"
                );
            }
        }
        Err(err) => {
            tracing::error!("[TempVoice] Nie udało się utworzyć kanału tymczasowego: {err}");
        }
    }
}

async fn handle_voice_update(
    ctx: &Context,
    old: Option<&serenity::all::VoiceState>,
    new: &serenity::all::VoiceState,
) {
    let Some(guild_id) = new.guild_id else {
        return;
    };
    let left = old.and_then(|state| state.channel_id);
    let joined = new.channel_id;
    let settings = state().settings_shared();
    if let Some(hub) = parse_channel(&settings.voice_hub)
        && joined == Some(hub) && left != Some(hub) {
            let member: Option<Member> = if let Some(member) = new.member.as_ref() {
                Some(member.clone())
            } else if let Some(member) = old.and_then(|state| state.member.clone()) {
                Some(member)
            } else {
                ctx.http.get_member(guild_id, new.user_id).await.ok()
            };
            if let Some(member) = member {
                create_temp_channel(ctx, guild_id, hub, &member).await;
            }
        }
    if left == joined {
        return;
    }
    if let Some(left_channel) = left
        && is_temp_channel(left_channel) {
            let empty = ctx
                .cache
                .guild(guild_id)
                .map(|guild| {
                    !guild
                        .voice_states
                        .iter()
                        .any(|voice| voice.channel_id == Some(left_channel) && voice.user_id != new.user_id)
                })
                .unwrap_or(false);
            if empty {
                forget_temp_channel(left_channel);
                if let Err(err) = ctx.http.delete_channel(left_channel.into(), None).await {
                    tracing::error!(
                        "[TempVoice] Nie udało się usunąć kanału tymczasowego: {err}"
                    );
                }
            }
        }
}

async fn cleanup_temp_channels(ctx: &Context) {
    let ids = state().temp_voice.read(|list| list.clone());
    for raw in ids {
        if raw <= 0 {
            continue;
        }
        let channel_id = ChannelId::new(raw as u64);
        let mut found = false;
        let mut empty = false;
        for guild_id in ctx.cache.guilds() {
            let Some(guild) = ctx.cache.guild(guild_id) else {
                continue;
            };
            let exists = guild.viewable_channels.contains_key(&channel_id)
                || guild.obfuscated_channels.contains_key(&channel_id);
            if exists {
                found = true;
                empty = !guild
                    .voice_states
                    .iter()
                    .any(|voice| voice.channel_id == Some(channel_id));
                break;
            }
        }
        if found && empty {
            forget_temp_channel(channel_id);
            if let Err(err) = ctx.http.delete_channel(channel_id.into(), None).await {
                tracing::error!("[TempVoice] Nie udało się usunąć kanału tymczasowego: {err}");
            }
        }
    }
}

pub struct TempVoiceHandler;

impl crate::core::EventHandler for TempVoiceHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[VoiceStateUpdate, Ready]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match event {
                FullEvent::VoiceStateUpdate { old, new, .. } => {
                    handle_voice_update(ctx, old.as_ref(), new).await;
                }
                FullEvent::Ready { .. } => {
                    let ctx = ctx.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(15)).await;
                        cleanup_temp_channels(&ctx).await;
                    });
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(TempVoiceHandler) as Box<dyn crate::core::EventHandler>,
    }
}
