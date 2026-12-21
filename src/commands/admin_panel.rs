use serenity::all::{
    ButtonStyle, CommandInteraction, ComponentInteraction, Context, CreateActionRow, CreateCommand,
    CreateComponent, CreateInteractionResponse, CreateInteractionResponseMessage, EditAttachments,
    EditInteractionResponse, GenericChannelId, MessageFlags, Permissions,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, SlashCommand,
};
use crate::state::state;
use crate::ui::{self, Assets, Panel, button};
use crate::utils::interaction::{component_reply_panel, is_admin, reply_panel};

const PREFIX: &str = "adminpub:";

async fn resolve_channel(
    ctx: &Context,
    configured: &str,
    fallback: GenericChannelId,
) -> GenericChannelId {
    if let Ok(raw) = configured.trim().parse::<u64>() {
        let id = GenericChannelId::new(raw);
        if ctx.http.get_channel(id).await.is_ok() {
            return id;
        }
    }
    fallback
}

fn member_is_admin(interaction: &ComponentInteraction) -> bool {
    interaction
        .member
        .as_ref()
        .and_then(|member| member.permissions)
        .is_some_and(|perms| perms.contains(Permissions::ADMINISTRATOR))
}

async fn edit_admin_response(ctx: &Context, interaction: &ComponentInteraction, panel: Panel) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut edit = EditInteractionResponse::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        let mut attachments = EditAttachments::new();
        for file in files {
            attachments = attachments.add(file);
        }
        edit = edit.attachments(attachments);
    }
    if let Err(err) = interaction.edit_response(&ctx.http, edit).await {
        tracing::error!("[AdminPanel] Blad edycji odpowiedzi: {err}");
    }
}

struct AdminPanelCommand;

impl SlashCommand for AdminPanelCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("panel")
            .description("Panel administracyjny z przyciskami publikacji (Admin)")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if command.guild_id.is_none() || command.member.is_none() {
                return;
            }
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień."), true).await;
                return;
            }
            let panel = ui::brand("Panel administracyjny")
                .banner("banner2.png", Assets::banner2())
                .section(
                    "attachment://icon.png",
                    concat!(
                        "## `🛠️`〡Panel administracyjny\n",
                        "`✨`〡Wszystkie panele serwera w jednym miejscu.\n",
                        "-# Kliknij przycisk, aby opublikować wybrany panel."
                    ),
                )
                .separator()
                .field("`🎫`〡Zgłoszenia", "Panel ticketów na kanale zgłoszeń.")
                .field("`📜`〡Regulamin", "Dwie wiadomości z przyciskiem akceptacji.")
                .field("`🎨`〡Role", "Panel personalizacji na tym kanale.")
                .field(
                    "`❓`〡Pytanie dnia",
                    "Publikuje pytanie na skonfigurowanym kanale.",
                )
                .field("`📺`〡Anime", "Publikuje harmonogram premier.")
                .separator()
                .row(CreateActionRow::buttons(vec![
                    button(
                        format!("{PREFIX}ticket"),
                        "🎫〡Ticket",
                        ButtonStyle::Primary,
                    ),
                    button(
                        format!("{PREFIX}rules"),
                        "📜〡Regulamin",
                        ButtonStyle::Primary,
                    ),
                    button(
                        format!("{PREFIX}roles"),
                        "🎨〡Role",
                        ButtonStyle::Primary,
                    ),
                ]))
                .row(CreateActionRow::buttons(vec![
                    button(
                        format!("{PREFIX}question"),
                        "❓〡Pytanie dnia",
                        ButtonStyle::Secondary,
                    ),
                    button(
                        format!("{PREFIX}anime"),
                        "📺〡Anime",
                        ButtonStyle::Secondary,
                    ),
                ]))
                .footer()
                .add_file_bytes("icon.png", Assets::icon());
            reply_panel(ctx, command, panel, false).await;
        })
    }
}

struct AdminPanelButton;

impl ButtonHandler for AdminPanelButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            let Some(action) = id.strip_prefix(PREFIX) else {
                return;
            };
            let Some(guild_id) = interaction.guild_id else {
                return;
            };
            if !member_is_admin(interaction) {
                component_reply_panel(ctx, interaction, ui::error("Brak uprawnień."), true).await;
                return;
            }
            let result = interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Defer(
                        CreateInteractionResponseMessage::new().ephemeral(true),
                    ),
                )
                .await;
            crate::utils::interaction::record_response(result.is_ok());
            if result.is_err() {
                return;
            }

            let settings = state().settings();
            match action {
                "ticket" => {
                    let destination = resolve_channel(
                        ctx,
                        &settings.ticket_channel,
                        interaction.channel_id,
                    )
                    .await;
                    match crate::commands::ticket::publish_panel(ctx, destination).await {
                        Ok(()) => {
                            edit_admin_response(
                                ctx,
                                interaction,
                                ui::success("Panel zgłoszeń został opublikowany."),
                            )
                            .await;
                        }
                        Err(err) => {
                            tracing::error!("[AdminPanel] {err}");
                            edit_admin_response(
                                ctx,
                                interaction,
                                ui::error("Nie udało się opublikować panelu.").text(
                                    "Sprawdź uprawnienia bota na tym kanale.",
                                ),
                            )
                            .await;
                        }
                    }
                }
                "rules" => {
                    let destination = resolve_channel(
                        ctx,
                        &settings.rules_channel,
                        interaction.channel_id,
                    )
                    .await;
                    match crate::commands::regulamin::publish(ctx, guild_id, destination).await {
                        Ok(()) => {
                            edit_admin_response(
                                ctx,
                                interaction,
                                ui::success("Panel regulaminu został opublikowany."),
                            )
                            .await;
                        }
                        Err(message) => {
                            edit_admin_response(ctx, interaction, ui::error(message)).await;
                        }
                    }
                }
                "roles" => {
                    match crate::commands::roles::publish(ctx, guild_id, interaction.channel_id).await
                    {
                        Ok(()) => {
                            edit_admin_response(
                                ctx,
                                interaction,
                                ui::success("Panel ról został opublikowany."),
                            )
                            .await;
                        }
                        Err(message) => {
                            edit_admin_response(ctx, interaction, ui::error(message)).await;
                        }
                    }
                }
                "question" => {
                    let channel_mention = if settings.question_channel.trim().is_empty() {
                        "`nie skonfigurowano`".to_string()
                    } else {
                        format!("<#{}>", settings.question_channel.trim())
                    };
                    match crate::commands::daily_question::publish_random(ctx, false).await {
                        Ok(channel_id) => {
                            let panel = ui::success("Pytanie dnia wysłane").text(format!(
                                "Opublikowano na kanale <#{channel_id}>."
                            ));
                            edit_admin_response(ctx, interaction, panel).await;
                        }
                        Err(err) => {
                            let panel = ui::error("Nie udało się wysłać pytania").text(format!(
                                "Sprawdź kanał {channel_mention} oraz bazę pytań.\n{err}"
                            ));
                            edit_admin_response(ctx, interaction, panel).await;
                        }
                    }
                }
                "anime" => {
                    match crate::commands::anime::publish_schedule(ctx, Some(guild_id)).await {
                        Ok((count, message_id)) => {
                            let panel = ui::success("Harmonogram anime opublikowany").text(format!(
                                "Wyslano **{count}** premier. Message ID: `{}`.",
                                message_id.get()
                            ));
                            edit_admin_response(ctx, interaction, panel).await;
                        }
                        Err(err) => {
                            let panel = ui::error("Nie udalo sie opublikowac harmonogramu")
                                .text(format!("{err}\nSprawdz kanal i ustawienia anime."));
                            edit_admin_response(ctx, interaction, panel).await;
                        }
                    }
                }
                _ => {
                    edit_admin_response(ctx, interaction, ui::error("Nieznana akcja panelu.")).await;
                }
            }
        })
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(AdminPanelCommand),
    }
}

inventory::submit! {
    ButtonRegistration {
        key: PREFIX,
        create: || Box::new(AdminPanelButton),
    }
}
