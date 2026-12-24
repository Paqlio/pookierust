use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serenity::all::{
    ChannelId, Context, CreateAllowedMentions, CreateButton, CreateMessage, EditChannel, FullEvent,
    GenericChannelId, GuildId, Member, RoleId,
};

use crate::core::{BoxFuture, EventRegistration};
use crate::state::state;
use crate::ui::{self, link_button};
use crate::ui::card::render_welcome;
use crate::utils::images::load_avatar;
use crate::utils::interaction::{member_avatar, send_panel_to_channel};

fn render_placeholders(template: &str, member: &Member, guild_name: &str, member_count: u64) -> String {
    let member_mention = format!("<@{}>", member.user.id);
    let member_id = member.user.id.to_string();
    let count = member_count.to_string();
    let display = member.display_name().to_string();
    let user_name = member.user.name.to_string();
    crate::storage::templates::render(
        template,
        &[
            ("user.mention", member_mention.as_str()),
            ("user.id", member_id.as_str()),
            ("user.name", user_name.as_str()),
            ("user.display_name", display.as_str()),
            ("guild.name", guild_name),
            ("member.count", count.as_str()),
        ],
    )
}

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
        let template = crate::storage::templates::content_or(
            &guild_id.to_string(),
            "welcome.counter_format",
            &settings.voice_counter_format,
        );
        let count = member_count.to_string();
        let name = crate::storage::templates::render(&template, &[("count", count.as_str())]);
        let name: String = name.chars().take(100).collect();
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
    let settings = state().settings_shared();
    let Some(channel_id) = parse_channel(&settings.welcome_chat_channel) else {
        return;
    };
    let guild_name = ctx
        .cache
        .guild(member.guild_id)
        .map(|guild| guild.name.to_string())
        .unwrap_or_default();
    let member_count = ctx
        .cache
        .guild(member.guild_id)
        .map(|guild| guild.member_count.get() as u64)
        .unwrap_or(0);
    let template = crate::storage::templates::content_or(
        &member.guild_id.to_string(),
        "welcome.chat",
        &settings.welcome_chat_message,
    );
    let content = render_placeholders(&template, member, &guild_name, member_count);
    if content.trim().is_empty() {
        return;
    }
    let message = CreateMessage::new()
        .content(content.chars().take(1900).collect::<String>())
        .allowed_mentions(CreateAllowedMentions::new());
    if let Err(err) = GenericChannelId::new(channel_id.get())
        .send_message(&ctx.http, message)
        .await
    {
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
    let guild_name = ctx
        .cache
        .guild(guild_id)
        .map(|guild| guild.name.to_string())
        .unwrap_or_default();
    let guild_key = guild_id.to_string();
    let intro_template = crate::storage::templates::content_or(
        &guild_key,
        "welcome.card_intro",
        &settings.welcome_card_intro,
    );
    let start_template = crate::storage::templates::content_or(
        &guild_key,
        "welcome.card_start",
        &settings.welcome_card_start,
    );
    let intro = render_placeholders(&intro_template, member, &guild_name, member_count);
    let start_text = render_placeholders(&start_template, member, &guild_name, member_count);
    let mut panel = ui::brand("Nowy czlonek spolecznosci!")
        .section(avatar_url, intro)
        .separator()
        .banner("welcome.png", png)
        .separator()
        .field("Zacznij od", start_text)
        .separator();
    let mut buttons: Vec<CreateButton<'static>> = Vec::new();
    for (channel, label) in [
        (&settings.rules_channel, "Regulamin"),
        (&settings.roles_channel, "Role"),
        (&settings.intro_channel, "Przedstaw się"),
    ] {
        if parse_channel(channel).is_some() {
            buttons.push(link_button(format!("{base_url}{}", channel.trim()), label));
        }
    }
    if !buttons.is_empty() {
        panel = panel.buttons(buttons);
    }
    panel = panel.footer();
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
