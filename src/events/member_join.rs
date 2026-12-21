use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serenity::all::{
    ChannelId, Context, CreateMessage, EditChannel, FullEvent, GenericChannelId, GuildId, Member, RoleId,
};

use crate::core::{BoxFuture, EventRegistration};
use crate::state::state;
use crate::ui::{self, link_button};
use crate::ui::card::render_welcome;
use crate::utils::images::load_avatar;
use crate::utils::interaction::{member_avatar, send_panel_to_channel};

const ROLES_CHANNEL: &str = "1496571876837687462";
const INTRO_CHANNEL: &str = "1568759378419515392";
const TEXT_CHANNEL: u64 = 1490454250894004376;

fn pending_counters() -> &'static Mutex<HashSet<u64>> {
    static PENDING: OnceLock<Mutex<HashSet<u64>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashSet::new()))
}

fn parse_role(value: &str) -> Option<RoleId> {
    value.trim().parse::<u64>().ok().map(RoleId::new)
}

fn parse_channel(value: &str) -> Option<ChannelId> {
    value.trim().parse::<u64>().ok().map(ChannelId::new)
}

fn update_counter(ctx: &Context, guild_id: GuildId) {
    {
        let Ok(mut pending) = pending_counters().lock() else {
            return;
        };
        if !pending.insert(guild_id.get()) {
            return;
        }
    }
    let ctx = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        if let Ok(mut pending) = pending_counters().lock() {
            pending.remove(&guild_id.get());
        }
        let settings = state().settings_shared();
        let Some(channel_id) = parse_channel(&settings.voice_counter) else {
            return;
        };
        let Some(member_count) = ctx.cache.guild(guild_id).map(|guild| guild.member_count.get())
        else {
            return;
        };
        let name = format!("👥┊ osób: {member_count}");
        let current_name = ctx
            .cache
            .guild(guild_id)
            .and_then(|guild| guild.viewable_channels.get(&channel_id).map(|c| c.base.name.to_string()));
        if current_name.as_deref() == Some(name.as_str()) {
            return;
        }
        if let Err(err) = channel_id
            .edit(&ctx.http, EditChannel::new().name(name))
            .await
        {
            tracing::error!("[MemberJoin] Nie udało się zaktualizować licznika: {err}");
        }
    });
}

async fn assign_auto_role(ctx: &Context, member: &Member) {
    let settings = state().settings_shared();
    let Some(role_id) = parse_role(&settings.auto_role) else {
        return;
    };
    if member.roles.contains(&role_id) {
        return;
    }
    if let Some(guild) = ctx.cache.guild(member.guild_id) {
        let Some(role) = guild.roles.get(&role_id) else {
            return;
        };
        if role.managed() {
            return;
        }
    }
    if let Err(err) = member
        .guild_id
        .add_member_role(&ctx.http, member.user.id, role_id, None)
        .await
    {
        tracing::error!("[MemberJoin] Nie udało się nadać roli automatycznej: {err}");
    }
}

async fn send_chat_welcome(ctx: &Context, member: &Member) {
    let content = format!("`👋`〡Hej <@{}>! Miło, że jesteś z nami!", member.user.id);
    if let Err(err) = GenericChannelId::new(TEXT_CHANNEL).send_message(&ctx.http, CreateMessage::new().content(content)).await {
        tracing::error!("[MemberJoin] Nie udało się wysłać powitania na czacie: {err}");
    }
}

async fn send_welcome_card(ctx: &Context, member: &Member) {
    let settings = state().settings_shared();
    let Some(channel_id) = parse_channel(&settings.welcome_channel) else {
        return;
    };
    let guild_id = member.guild_id;
    let member_count = ctx
        .cache
        .guild(guild_id)
        .map(|guild| guild.member_count.get() as u64)
        .unwrap_or(0);
    let avatar_url = member_avatar(member);
    let avatar = load_avatar(&avatar_url).await;
    let joined = member.joined_at.map(|t| t.unix_timestamp()).unwrap_or(0);
    let display_name = member.display_name().to_string();
    let handle = member.user.name.to_string();
    let png = crate::utils::runtime::render(move || {
        render_welcome(
            &display_name,
            &handle,
            member_count,
            joined,
            avatar.as_ref(),
        )
    })
    .await;
    let Some(png) = png else {
        tracing::warn!("[MemberJoin] Pominięto karte powitalna - kolejka renderowania pelna.");
        return;
    };
    let base_url = format!("https://discord.com/channels/{guild_id}/");
    let intro = format!(
        "## `👋` Cześć, <@{}>!\n`🤹`〡Cieszymy się, że dołączasz do naszej społeczności.\nRozgość się i baw się dobrze!",
        member.user.id
    );
    let start_text = "Dopiero do nas dołączasz? 🌸\nZanim rozgościsz się w **Silly Kawiarence**, poznaj kilka podstawowych rzeczy!\n\n`📑` **Regulamin**\n-# Zapoznaj się z zasadami naszej społeczności.\n\n`🎭` **Personalizacja**\n-# Wybierz role, zainteresowania i kolor swojego nicku.\n\n`👋` **Przedstaw się**\n-# Napisz kilka słów o sobie i poznaj innych!";
    let panel = ui::brand("Nowy członek społeczności!")
        .section(avatar_url, intro)
        .separator()
        .banner("welcome.png", png)
        .separator()
        .field("`♾️`〡Zacznij od", start_text)
        .separator()
        .buttons(vec![
            link_button(
                format!("{base_url}{}", settings.rules_channel),
                "📑〡Regulamin",
            ),
            link_button(format!("{base_url}{ROLES_CHANNEL}"), "🎭〡Role"),
            link_button(format!("{base_url}{INTRO_CHANNEL}"), "👋〡Przedstaw się"),
        ])
        .footer();
    if let Err(err) = send_panel_to_channel(ctx, channel_id.into(), panel).await {
        tracing::error!("[MemberJoin] Nie udało się wysłać karty powitalnej: {err}");
    }
}

pub struct MemberJoinHandler;

impl crate::core::EventHandler for MemberJoinHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[GuildMemberAddition, GuildMemberRemoval]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match event {
                FullEvent::GuildMemberAddition { new_member, .. } => {
                    update_counter(ctx, new_member.guild_id);
                    if new_member.user.bot() {
                        return;
                    }
                    static BUDGET: tokio::sync::Semaphore =
                        tokio::sync::Semaphore::const_new(32);
                    let Ok(permit) = BUDGET.acquire().await else {
                        return;
                    };
                    let ctx = ctx.clone();
                    let member = new_member.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        assign_auto_role(&ctx, &member).await;
                        send_chat_welcome(&ctx, &member).await;
                        send_welcome_card(&ctx, &member).await;
                    });
                }
                FullEvent::GuildMemberRemoval { guild_id, .. } => {
                    update_counter(ctx, *guild_id);
                }
                _ => {}
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(MemberJoinHandler) as Box<dyn crate::core::EventHandler>,
    }
}
