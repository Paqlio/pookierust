use std::time::{SystemTime, UNIX_EPOCH};

use serenity::all::{
    ChannelType, CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    GenericChannelId, GetMessages, MessageId, Permissions,
};

use crate::core::{BoxFuture, CommandRegistration, SlashCommand};
use crate::state::state;
use crate::ui;
use crate::utils::interaction::{
    actor_id, defer, edit_panel, has_permission, integer_option, reply_panel,
    send_panel_to_channel,
};

struct ClearCommand;

impl SlashCommand for ClearCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("clear")
            .description("Usuń wybraną liczbę wiadomości z czatu (Admin)")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "ilosc",
                    "Liczba wiadomości do usunięcia (1-100)",
                )
                .required(true)
                .min_int_value(1)
                .max_int_value(100),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if command.guild_id.is_none() || command.member.is_none() {
                return;
            }
            if !has_permission(command, Permissions::MANAGE_MESSAGES) {
                reply_panel(
                    ctx,
                    command,
                    ui::error("Brak uprawnień")
                        .text("Wymagane uprawnienie: zarządzanie wiadomościami."),
                    true,
                )
                .await;
                return;
            }
            if !(command.app_permissions.contains(Permissions::MANAGE_MESSAGES)
                || command
                    .app_permissions
                    .contains(Permissions::ADMINISTRATOR))
            {
                reply_panel(
                    ctx,
                    command,
                    ui::error("Bot nie ma uprawnień")
                        .text("Nadaj botowi uprawnienie `MESSAGE_MANAGE` na tym kanale."),
                    true,
                )
                .await;
                return;
            }
            let Some(amount_raw) = integer_option(command, "ilosc") else {
                reply_panel(
                    ctx,
                    command,
                    ui::error("Podaj liczbę wiadomości do usunięcia (1-100)."),
                    true,
                )
                .await;
                return;
            };
            let amount = amount_raw.clamp(1, 100) as u8;
            if command.channel.base().kind != ChannelType::Text {
                reply_panel(
                    ctx,
                    command,
                    ui::error("Nieprawidłowy kanał")
                        .text("Tej komendy można użyć tylko na zwykłym kanale tekstowym."),
                    true,
                )
                .await;
                return;
            }

            defer(ctx, command, true).await;

            let channel_id = command.channel_id;
            let messages = match channel_id
                .messages(&ctx.http, GetMessages::new().limit(amount))
                .await
            {
                Ok(messages) => messages,
                Err(err) => {
                    tracing::error!("[Clear] {err}");
                    edit_panel(
                        ctx,
                        command,
                        ui::error("Nie udało się pobrać historii kanału."),
                    )
                    .await;
                    return;
                }
            };
            if messages.is_empty() {
                edit_panel(
                    ctx,
                    command,
                    ui::warn("Brak wiadomości do usunięcia."),
                )
                .await;
                return;
            }

            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0);
            let cutoff = now - 14 * 24 * 60 * 60;
            let to_delete: Vec<MessageId> = messages
                .iter()
                .filter(|message| message.timestamp.unix_timestamp() > cutoff)
                .map(|message| message.id)
                .collect();
            if to_delete.is_empty() {
                edit_panel(
                    ctx,
                    command,
                    ui::warn("Nie można usunąć tych wiadomości")
                        .text("Discord nie pozwala masowo usuwać wiadomości starszych niż 14 dni."),
                )
                .await;
                return;
            }

            match channel_id.delete_messages(&ctx.http, &to_delete, None).await {
                Ok(()) => {
                    let deleted = to_delete.len();
                    edit_panel(
                        ctx,
                        command,
                        ui::success("Czat wyczyszczony")
                            .text(format!("Usunięto **{deleted}** wiadomości.")),
                    )
                    .await;

                    let log_destination = state()
                        .settings()
                        .log_channel
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .map(GenericChannelId::new);
                    let Some(log_destination) = log_destination else {
                        return;
                    };
                    let log_panel = ui::warn("Czyszczenie czatu")
                        .field("Kanał", format!("<#{}>", channel_id.get()))
                        .field("Usunięto", format!("`{deleted}`"))
                        .field("Moderator", format!("<@{}>", actor_id(command).get()));
                    if let Err(err) = send_panel_to_channel(ctx, log_destination, log_panel).await {
                        tracing::error!("[Clear] {err}");
                    }
                }
                Err(err) => {
                    let message = err.to_string();
                    tracing::error!("[Clear] {message}");
                    let lower = message.to_lowercase();
                    if lower.contains("429") || lower.contains("rate limit") {
                        edit_panel(
                            ctx,
                            command,
                            ui::warn("Limit zapytań Discorda")
                                .text("Spróbuj ponownie za chwilę."),
                        )
                        .await;
                    } else {
                        edit_panel(
                            ctx,
                            command,
                            ui::error("Nie udało się usunąć wiadomości").text(message),
                        )
                        .await;
                    }
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(ClearCommand),
    }
}
