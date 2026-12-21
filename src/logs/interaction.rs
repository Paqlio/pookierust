use serenity::all::{
    ButtonStyle, ComponentInteraction, Context, CreateAttachment, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, Permissions,
};

use crate::config::Settings;
use crate::logs::database::LogRow;
use crate::logs::panel::{
    BULK_COLOR, INFO_COLOR, MessageLogPanelBuilder, PREFIX, action_row, escape, trim_text,
};
use crate::logs::service::{dashboard_url, transcript_bytes};
use crate::ui::{Panel, button, link_button};
use crate::utils::interaction::{component_reply_panel, component_update_panel};

enum Payload {
    Panel(Panel),
    Transcript { format: String, bytes: Vec<u8> },
    NotFound,
}

pub async fn handle_component(ctx: &Context, interaction: &ComponentInteraction) {
    let id = interaction.data.custom_id.as_str();
    if !id.starts_with(PREFIX) {
        return;
    }
    let settings = crate::state::state().settings();
    if !allowed(ctx, &settings, interaction) {
        let panel =
            crate::ui::error("Brak uprawnień").text("Nie masz dostępu do archiwum wiadomości.");
        component_reply_panel(ctx, interaction, panel, true).await;
        return;
    }
    let parts: Vec<&str> = id.split(':').collect();
    if parts.len() < 3 {
        return;
    }
    let action = parts[1];
    let guild_id = interaction
        .guild_id
        .map(|guild| guild.to_string())
        .unwrap_or_default();

    let defer =
        CreateInteractionResponse::Defer(CreateInteractionResponseMessage::new().ephemeral(true));
    let result = interaction.create_response(&ctx.http, defer).await;
    crate::utils::interaction::record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[MessageLogs] Blad defer: {err}");
        return;
    }

    let result = match action {
        "details" => {
            let channel_name = interaction_channel_name(interaction);
            details_payload(&guild_id, parts[2], &channel_name).await
        }
        "edits" => edits_payload(&guild_id, parts[2]).await,
        "attachments" => attachments_payload(&guild_id, parts[2]).await,
        "bulk" => match (
            parts.get(2).copied(),
            parts.get(3).and_then(|value| value.parse::<i64>().ok()),
            parts.get(4).and_then(|value| value.parse::<i64>().ok()),
        ) {
            (Some(channel_id), Some(from), Some(to)) => {
                bulk_payload(&guild_id, channel_id, from, to).await
            }
            _ => Ok(Payload::Panel(
                crate::ui::error("Błąd archiwum").text("Nie udało się odczytać danych."),
            )),
        },
        "transcript" => match (
            parts.get(2).copied(),
            parts.get(3).and_then(|value| value.parse::<i64>().ok()),
            parts.get(4).and_then(|value| value.parse::<i64>().ok()),
        ) {
            (Some(channel_id), Some(from), Some(to)) => {
                let raw_format = parts.get(5).copied().unwrap_or("txt");
                let format = match raw_format.to_ascii_lowercase().as_str() {
                    "json" => "json",
                    "html" => "html",
                    _ => "txt",
                }
                .to_string();
                transcript_payload(&guild_id, channel_id, from, to, format).await
            }
            _ => Ok(Payload::Panel(
                crate::ui::error("Błąd archiwum").text("Nie udało się odczytać danych."),
            )),
        },
        _ => Ok(Payload::Panel(
            crate::ui::error("Nieznana akcja").text("Nieprawidłowy identyfikator panelu."),
        )),
    };

    match result {
        Ok(Payload::Panel(panel)) => component_update_panel(ctx, interaction, panel).await,
        Ok(Payload::Transcript { format, bytes }) => {
            let followup = CreateInteractionResponseFollowup::new()
                .ephemeral(true)
                .add_file(CreateAttachment::bytes(
                    bytes,
                    format!("transcript.{format}"),
                ));
            if let Err(err) = interaction.create_followup(&ctx.http, followup).await {
                tracing::error!("[MessageLogs] Blad wysylki transkryptu: {err}");
            }
        }
        Ok(Payload::NotFound) => {
            component_update_panel(ctx, interaction, not_found()).await;
        }
        Err(err) => {
            let text = if err.trim().is_empty() {
                "Nie udało się odczytać danych.".to_string()
            } else {
                err
            };
            let panel = crate::ui::error("Błąd archiwum").text(text);
            component_update_panel(ctx, interaction, panel).await;
        }
    }
}

async fn details_payload(
    guild_id: &str,
    message_id: &str,
    channel_name: &str,
) -> Result<Payload, String> {
    let db = crate::logs::service().database_arc();
    let guild_id = guild_id.to_string();
    let message_id = message_id.to_string();
    let channel_name = channel_name.to_string();
    blocking(move || {
        let Some(stored) = db
            .find_message(&guild_id, &message_id)
            .map_err(|err| err.to_string())?
        else {
            return Ok(Payload::NotFound);
        };
        let versions = db
            .versions(&guild_id, &message_id)
            .map_err(|err| err.to_string())?;
        let attachments = db
            .attachments(&guild_id, &message_id)
            .map_err(|err| err.to_string())?;
        let panel = MessageLogPanelBuilder.details(&stored, &versions, &attachments, &channel_name);
        Ok(Payload::Panel(panel))
    })
    .await
}

async fn edits_payload(guild_id: &str, message_id: &str) -> Result<Payload, String> {
    let db = crate::logs::service().database_arc();
    let guild_id = guild_id.to_string();
    let message_id = message_id.to_string();
    blocking(move || {
        let Some(_stored) = db
            .find_message(&guild_id, &message_id)
            .map_err(|err| err.to_string())?
        else {
            return Ok(Payload::NotFound);
        };
        let versions = db
            .versions(&guild_id, &message_id)
            .map_err(|err| err.to_string())?;
        let mut panel = Panel::new("", INFO_COLOR).text(format!(
            "## Historia edycji\n-# `{}` · {} wersji",
            message_id,
            versions.len()
        ));
        if versions.is_empty() {
            panel = panel.text("Brak zapisanych wersji edycji.");
        } else {
            let mut text = String::new();
            for version in versions.iter().take(8) {
                text.push_str(&format!(
                    "### Wersja {}\n-# <t:{}:F>\n{}\n\n",
                    version.version,
                    version.edited_at / 1000,
                    trim_text(&version.content, 600)
                ));
            }
            panel = panel.text(text);
        }
        panel = panel.row(action_row(vec![
            button(
                format!("{PREFIX}details:{message_id}"),
                "Szczegóły",
                ButtonStyle::Secondary,
            ),
            link_button(dashboard_url(&guild_id), "Dashboard"),
        ]));
        Ok(Payload::Panel(panel))
    })
    .await
}

async fn attachments_payload(guild_id: &str, message_id: &str) -> Result<Payload, String> {
    let db = crate::logs::service().database_arc();
    let guild_id = guild_id.to_string();
    let message_id = message_id.to_string();
    blocking(move || {
        let Some(stored) = db
            .find_message(&guild_id, &message_id)
            .map_err(|err| err.to_string())?
        else {
            return Ok(Payload::NotFound);
        };
        let attachments = db
            .attachments(&guild_id, &message_id)
            .map_err(|err| err.to_string())?;
        Ok(Payload::Panel(
            MessageLogPanelBuilder.attachments(&stored, &attachments),
        ))
    })
    .await
}

async fn bulk_payload(
    guild_id: &str,
    channel_id: &str,
    from: i64,
    to: i64,
) -> Result<Payload, String> {
    let db = crate::logs::service().database_arc();
    let guild_id = guild_id.to_string();
    let channel_id = channel_id.to_string();
    blocking(move || {
        let rows = db
            .range(&guild_id, &channel_id, from, to, 500)
            .map_err(|err| err.to_string())?;
        Ok(Payload::Panel(bulk_messages_panel(&rows)))
    })
    .await
}

fn bulk_messages_panel(rows: &[LogRow]) -> Panel {
    let panel = Panel::new("", BULK_COLOR)
        .text(format!("## Usunięte wiadomości\n-# {} wpisów", rows.len()));
    let mut text = String::new();
    for row in rows.iter().take(20) {
        text.push_str(&format!(
            "**{}** · <t:{}:t>\n{}\n\n",
            escape(&row.author_name),
            row.created_at / 1000,
            trim_text(&row.content, 250)
        ));
    }
    panel.text(if text.is_empty() {
        "Brak zapisanych wiadomości.".to_string()
    } else {
        text
    })
}

async fn transcript_payload(
    guild_id: &str,
    channel_id: &str,
    from: i64,
    to: i64,
    format: String,
) -> Result<Payload, String> {
    let db = crate::logs::service().database_arc();
    let guild_id = guild_id.to_string();
    let channel_id = channel_id.to_string();
    let format_for_query = format.clone();
    blocking(move || {
        let rows = db
            .range(&guild_id, &channel_id, from, to, 500)
            .map_err(|err| err.to_string())?;
        let bytes = transcript_bytes(&rows, &format_for_query);
        Ok(Payload::Transcript { format, bytes })
    })
    .await
}

async fn blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    match tokio::task::spawn_blocking(task).await {
        Ok(result) => result,
        Err(err) => Err(err.to_string()),
    }
}

fn interaction_channel_name(interaction: &ComponentInteraction) -> String {
    interaction
        .channel
        .base()
        .name
        .as_ref()
        .map(|name| name.to_string())
        .unwrap_or_else(|| "nieznany".to_string())
}

fn allowed(ctx: &Context, settings: &Settings, interaction: &ComponentInteraction) -> bool {
    let Some(member) = interaction.member.as_deref() else {
        return false;
    };
    if let Some(permissions) = member.permissions
        && (permissions.contains(Permissions::ADMINISTRATOR)
            || permissions.contains(Permissions::MODERATE_MEMBERS)
            || permissions.contains(Permissions::KICK_MEMBERS)
            || permissions.contains(Permissions::BAN_MEMBERS)
            || permissions.contains(Permissions::MANAGE_CHANNELS))
    {
        return true;
    }
    if let Some(guild_id) = interaction.guild_id
        && let Some(guild) = ctx.cache.guild(guild_id)
        && guild.owner_id == member.user.id
    {
        return true;
    }
    if !settings.support_role.trim().is_empty()
        && member
            .roles
            .iter()
            .any(|role| role.to_string() == settings.support_role.trim())
    {
        return true;
    }
    member.roles.iter().any(|role| {
        settings
            .message_log_archive_roles
            .iter()
            .any(|id| id == &role.to_string())
    })
}

fn not_found() -> Panel {
    crate::ui::error("Nie znaleziono wpisu")
        .text("Wiadomość nie została zarejestrowana albo została usunięta z archiwum.")
}
