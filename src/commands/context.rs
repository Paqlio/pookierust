use serenity::all::{
    CommandInteraction, CommandType, Context, CreateCommand, Permissions, UserId,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::state::state;
use crate::ui::{self, card};
use crate::utils::interaction::{avatar_url, defer, edit_panel, reply_panel};

struct ContextCommand {
    name: &'static str,
}

impl SlashCommand for ContextCommand {
    fn build(&self) -> CreateCommand<'static> {
        let kind = match self.name {
            "Wyświetl ranking" | "Historia moderacji" => CommandType::User,
            "Szczegóły wiadomości" | "Historia edycji" => CommandType::Message,
            _ => CommandType::User,
        };
        CreateCommand::new(self.name).kind(kind)
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match self.name {
                "Profil użytkownika" => {
                    let Some(user_id) = target_user_id(command) else {
                        return;
                    };
                    let user = command.data.resolved.users.get(&user_id).cloned();
                    crate::commands::user::show_profile(ctx, command, user, Some(user_id)).await;
                }
                "Wyświetl ranking" => handle_ranking(ctx, command).await,
                "Historia moderacji" => handle_moderation_history(ctx, command).await,
                "Szczegóły wiadomości" => handle_message_details(ctx, command, false).await,
                "Historia edycji" => handle_message_details(ctx, command, true).await,
                _ => {}
            }
        })
    }
}

fn target_user_id(command: &CommandInteraction) -> Option<UserId> {
    command.data.target_id.map(|id| id.to_user_id())
}

fn target_message_id(command: &CommandInteraction) -> Option<serenity::all::MessageId> {
    command.data.target_id.map(|id| id.to_message_id())
}

fn context_permission(command: &CommandInteraction, permission: Permissions) -> bool {
    let member = command
        .member
        .as_ref()
        .and_then(|member| member.permissions)
        .unwrap_or(command.app_permissions);
    member.contains(Permissions::ADMINISTRATOR) || member.contains(permission)
}

async fn handle_ranking(ctx: &Context, command: &CommandInteraction) {
    let Some(target_id) = target_user_id(command) else {
        return;
    };
    let user = command.data.resolved.users.get(&target_id).cloned();
    let name = user
        .as_ref()
        .map(|user| user.display_name().to_string())
        .unwrap_or_else(|| target_id.get().to_string());
    let handle = user
        .as_ref()
        .map(|user| user.name.to_string())
        .unwrap_or_else(|| target_id.get().to_string());
    let avatar = user.as_ref().map(avatar_url).unwrap_or_default();
    let id_string = target_id.get().to_string();
    let state = crate::state::state();
    let entry = state.levels.snapshot(&id_string).unwrap_or_default();
    let ranks = state.levels.rank(&id_string);
    defer(ctx, command, false).await;
    let avatar_image = crate::utils::images::load_avatar(&avatar).await;
    let name_clone = name.clone();
    let handle_clone = handle.clone();
    let png = crate::utils::runtime::render(move || {
        card::render_rank(
            &name_clone,
            &handle_clone,
            entry.text_level,
            entry.text_xp,
            entry.voice_level,
            entry.voice_xp,
            ranks[0],
            ranks[1],
            ranks[2],
            avatar_image.as_ref(),
        )
    })
    .await;
    let panel = match png {
        Some(png) => ui::brand("")
            .gallery_bytes("rank.png", png)
            .field(
                "`🏆`〡Ranking",
                format!("#{} (TC #{} • VC #{})", ranks[0], ranks[1], ranks[2]),
            )
            .footer(),
        None => ui::error("Nie udało się wygenerować karty")
            .text("Spróbuj ponownie za chwilę.")
            .footer(),
    };
    edit_panel(ctx, command, panel).await;
}

async fn handle_moderation_history(ctx: &Context, command: &CommandInteraction) {
    if !context_permission(command, Permissions::MODERATE_MEMBERS) {
        reply_panel(
            ctx,
            command,
            ui::error("Brak uprawnień")
                .text("Wymagane uprawnienie: moderowanie członków.")
                .footer(),
            true,
        )
        .await;
        return;
    }
    let Some(target_id) = target_user_id(command) else {
        return;
    };
    let list = state().warnings.read(|map| {
        map.get(&target_id.get().to_string())
            .cloned()
            .unwrap_or_default()
    });
    if list.is_empty() {
        let panel = ui::warn("Brak ostrzeżeń")
            .text(format!("<@{target_id}> nie ma żadnych ostrzeżeń."))
            .footer();
        reply_panel(ctx, command, panel, true).await;
        return;
    }
    let mut panel = ui::brand("Historia moderacji").text(format!(
        "`👤`〡<@{target_id}> — **{}** ostrzeżeń",
        list.len()
    ));
    for (index, warning) in list.iter().rev().take(10).enumerate() {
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
            format!("`⚠️`〡#{} · <t:{}:R>", list.len() - index, warning.at),
            format!("`🛡️` {moderator}\n{reason}"),
        );
    }
    reply_panel(ctx, command, panel.footer(), true).await;
}

async fn handle_message_details(
    ctx: &Context,
    command: &CommandInteraction,
    edits_only: bool,
) {
    if !context_permission(command, Permissions::MODERATE_MEMBERS)
        && !context_permission(command, Permissions::MANAGE_MESSAGES)
    {
        reply_panel(
            ctx,
            command,
            ui::error("Brak uprawnień")
                .text("Ta funkcja wymaga uprawnień moderacji lub zarządzania wiadomościami.")
                .footer(),
            true,
        )
        .await;
        return;
    }
    let Some(guild_id) = command.guild_id else {
        return;
    };
    let Some(message_id) = target_message_id(command) else {
        return;
    };
    let guild_key = guild_id.get().to_string();
    let message_key = message_id.get().to_string();
    defer(ctx, command, true).await;
    let details = tokio::task::spawn_blocking(move || {
        crate::logs::try_service()
            .and_then(|service| service.message_details(&guild_key, &message_key).ok().flatten())
    })
    .await
    .ok()
    .flatten();
    let panel = match details {
        Some(details) if edits_only => {
            let mut panel = ui::brand("Historia edycji").text(format!(
                "## Historia edycji\n-# `{}` · {} wersji",
                message_id,
                details.versions.len()
            ));
            if details.versions.is_empty() {
                panel = panel.text("Brak zapisanych wersji edycji.");
            } else {
                for version in details.versions.iter().take(8) {
                    panel = panel.text(format!(
                        "### Wersja {}\n-# <t:{}:F>\n{}",
                        version.version,
                        version.edited_at / 1000,
                        ui::trim_utf16(&version.content, 600)
                    ));
                }
            }
            panel.footer()
        }
        Some(details) => crate::logs::MessageLogPanelBuilder
            .details(
                &details.stored,
                &details.versions,
                &details.attachments,
                &format!("kanał <#{}>", details.stored.snapshot.channel_id),
            )
            .footer(),
        None => ui::warn("Brak zapisanej wiadomości")
            .text("Ta wiadomość nie znajduje się w logach wiadomości.")
            .footer(),
    };
    edit_panel(ctx, command, panel).await;
}

inventory::submit! {
    CommandRegistration { create: || Box::new(ContextCommand { name: "Profil użytkownika" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(ContextCommand { name: "Wyświetl ranking" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(ContextCommand { name: "Historia moderacji" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(ContextCommand { name: "Szczegóły wiadomości" }) }
}
inventory::submit! {
    CommandRegistration { create: || Box::new(ContextCommand { name: "Historia edycji" }) }
}
