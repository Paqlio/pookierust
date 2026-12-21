use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use chrono_tz::Europe::Warsaw;
use serenity::all::{
    ButtonStyle, Channel, ChannelId, ChannelType, CommandInteraction, CommandOptionType, Component,
    ComponentInteraction, ContainerComponent, Context, CreateChannel,
    CreateCommand, CreateCommandOption, CreateComponent, CreateInputText, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateLabel, CreateModal, CreateModalComponent, EditAttachments,
    EditChannel, EditInteractionResponse, GenericChannelId, GetMessages, GuildId, InputTextStyle,
    LabelComponent, Message, MessageFlags, MessageId, ModalComponent, ModalInteraction,
    PermissionOverwrite, PermissionOverwriteType, Permissions, RoleId, SectionComponent, UserId,
};

use crate::config::LINK;
use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, ModalHandler,
    ModalRegistration, SlashCommand,
};
use crate::state::state;
use crate::ui::{self, Assets, Panel, button, link_button};
use crate::utils::interaction::{
    avatar_url, component_reply_panel, defer, edit_panel, is_admin, modal_reply_panel, reply_panel,
    send_panel_to_channel, user_option_id,
};

const TOPIC_PREFIX: &str = "creator:";
const OPEN_ID: &str = "ticket";
const MODAL_ID: &str = "ticket_modal";
const CLOSE_ID: &str = "off";
const CONFIRM_ID: &str = "off1";
const COUNTDOWN_SECONDS: i32 = 5;
const MAX_ARCHIVE_MESSAGES: usize = 2000;

fn creator_id(topic: &str) -> Option<&str> {
    topic.strip_prefix(TOPIC_PREFIX).map(|rest| rest.split(',').next().unwrap_or(""))
}

fn make_slug(subject: &str) -> String {
    let mut out = String::new();
    for ch in subject.to_lowercase().chars() {
        let mapped = match ch {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            c if c.is_ascii_alphanumeric() || c == '_' => c,
            _ => '-',
        };
        if mapped == '-' {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push(mapped);
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        return "ticket".to_string();
    }
    out.truncate(20);
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "ticket".to_string()
    } else {
        out
    }
}

async fn has_open_ticket(
    ctx: &Context,
    guild_id: GuildId,
    category_id: ChannelId,
    user_id: UserId,
) -> Result<bool, ()> {
    let category = ctx.http.get_channel(category_id.widen()).await.map_err(|_| ())?;
    match category {
        Channel::GuildViewable(ch) if ch.base.kind == ChannelType::Category => {}
        _ => return Err(()),
    }
    let channels = ctx.http.get_channels(guild_id).await.map_err(|_| ())?;
    let uid = user_id.get().to_string();
    Ok(channels.iter().any(|ch| {
        ch.parent_id == Some(category_id)
            && ch
                .topic
                .as_ref()
                .map(|topic| topic.as_str())
                .and_then(|topic| creator_id(topic))
                == Some(uid.as_str())
    }))
}

async fn pick_destination(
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

pub async fn publish_panel(ctx: &Context, destination: GenericChannelId) -> Result<(), String> {
    let panel = ui::brand("Centrum zgłoszeń")
        .banner("banner2.png", Assets::banner2())
        .section(
            "attachment://icon.png",
            "## `📝`〡Centrum zgłoszeń\n`🎫`〡Potrzebujesz pomocy albo chcesz coś zgłosić?\nOtwórz ticket, a nasz zespół zajmie się sprawą!\n-# Rozmowa odbywa się w prywatnym kanale.",
        )
        .separator()
        .field(
            "`🤔`〡Jak to działa",
            "Kliknij przycisk poniżej i opisz sprawę w formularzu.\n-# Powstanie prywatny kanał widoczny tylko dla Ciebie i personelu.",
        )
        .separator()
        .field(
            "`✏️`〡Zanim napiszesz",
            "Opisz problem możliwie dokładnie i dołącz zrzuty ekranu.\n-# Zgłoszenia bez treści lub zakładane dla żartu będą zamykane.",
        )
        .buttons(vec![button(OPEN_ID, "🎫〡Otwórz ticket", ButtonStyle::Success)])
        .footer()
        .add_file_bytes("icon.png", Assets::icon());

    send_panel_to_channel(ctx, destination, panel)
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

// ---------------------------------------------------------------- /ticket

struct TicketCommand;

impl SlashCommand for TicketCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("ticket").description("Opublikuj panel centrum pomocy (Admin)")
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień."), true).await;
                return;
            }
            if command.guild_id.is_none() {
                return;
            }
            defer(ctx, command, true).await;
            let settings = state().settings();
            let destination = pick_destination(ctx, &settings.ticket_channel, command.channel_id).await;
            match publish_panel(ctx, destination).await {
                Ok(()) => {
                    edit_panel(
                        ctx,
                        command,
                        ui::success("Panel zgłoszeń został opublikowany."),
                    )
                    .await;
                }
                Err(err) => {
                    tracing::error!("[Ticket] {err}");
                    edit_panel(
                        ctx,
                        command,
                        ui::error("Nie udało się opublikować panelu.")
                            .text("Sprawdź uprawnienia bota na tym kanale."),
                    )
                    .await;
                }
            }
        })
    }
}

// ---------------------------------------------------------------- /adduser

struct AddUserCommand;

impl SlashCommand for AddUserCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("adduser")
            .description("Dodaj użytkownika do aktywnego zgłoszenia (Admin)")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::User,
                    "uzytkownik",
                    "Użytkownik do dodania",
                )
                .required(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(guild_id) = command.guild_id else {
                return;
            };
            if !is_admin(command) {
                reply_panel(ctx, command, ui::error("Brak uprawnień."), true).await;
                return;
            }
            let Some(target_id) = user_option_id(command, "uzytkownik") else {
                reply_panel(ctx, command, ui::error("Nie wskazano użytkownika."), true).await;
                return;
            };
            let channel_id = command.channel_id.expect_channel();
            let channel = match channel_id.to_guild_channel(&ctx.http, Some(guild_id)).await {
                Ok(ch) if ch.base.kind == ChannelType::Text => ch,
                _ => {
                    reply_panel(ctx, command, ui::error("To nie jest kanał zgłoszenia."), true).await;
                    return;
                }
            };
            let Some(topic) = channel.topic.as_ref().map(|topic| topic.as_str().to_string()) else {
                reply_panel(ctx, command, ui::error("To nie jest kanał zgłoszenia."), true).await;
                return;
            };
            if !topic.starts_with(TOPIC_PREFIX) {
                reply_panel(ctx, command, ui::error("To nie jest kanał zgłoszenia."), true).await;
                return;
            }
            let target_raw = target_id.get().to_string();
            if topic
                .strip_prefix(TOPIC_PREFIX)
                .unwrap_or("")
                .split(',')
                .any(|entry| entry == target_raw.as_str())
            {
                reply_panel(
                    ctx,
                    command,
                    ui::warn("Ten użytkownik ma już dostęp do zgłoszenia."),
                    true,
                )
                .await;
                return;
            }
            if guild_id.member(&ctx.http, target_id).await.is_err() {
                reply_panel(
                    ctx,
                    command,
                    ui::error("Użytkownik nie należy do tego serwera."),
                    true,
                )
                .await;
                return;
            }

            defer(ctx, command, true).await;

            let overwrite = PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::ATTACH_FILES
                    | Permissions::READ_MESSAGE_HISTORY,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(target_id),
            };
            if let Err(err) = channel_id.create_permission(&ctx.http, overwrite, None).await {
                tracing::error!("[Ticket] {err}");
                edit_panel(
                    ctx,
                    command,
                    ui::error("Nie udało się nadać dostępu. Sprawdź uprawnienia bota."),
                )
                .await;
                return;
            }
            let new_topic = format!("{topic},{target_raw}");
            if let Err(err) = channel_id
                .edit(&ctx.http, EditChannel::new().topic(new_topic))
                .await
            {
                tracing::error!("[Ticket] {err}");
                edit_panel(
                    ctx,
                    command,
                    ui::error("Dodano uprawnienia, ale nie udało się zapisać listy użytkowników."),
                )
                .await;
                return;
            }
            edit_panel(
                ctx,
                command,
                ui::success("Użytkownik dodany").text(format!(
                    "`➕`〡<@{}> ma teraz dostęp do tego zgłoszenia.",
                    target_id.get()
                )),
            )
            .await;
        })
    }
}

// ---------------------------------------------------------------- przycisk "otwórz ticket"

struct TicketButton;

impl ButtonHandler for TicketButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != OPEN_ID {
                return;
            }
            let Some(guild_id) = interaction.guild_id else {
                return;
            };
            let settings = state().settings();
            let Some(category_id) = settings
                .ticket_category
                .trim()
                .parse::<u64>()
                .ok()
                .map(ChannelId::new)
            else {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Kategoria zgłoszeń nie została znaleziona."),
                    true,
                )
                .await;
                return;
            };
            match has_open_ticket(ctx, guild_id, category_id, interaction.user.id).await {
                Err(()) => {
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::error("Kategoria zgłoszeń nie została znaleziona."),
                        true,
                    )
                    .await;
                    return;
                }
                Ok(true) => {
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::warn("Masz już otwarte zgłoszenie")
                            .text("Zamknij poprzednie zgłoszenie, zanim utworzysz nowe."),
                        true,
                    )
                    .await;
                    return;
                }
                Ok(false) => {}
            }

            let subject = CreateInputText::new(InputTextStyle::Short, "subject")
                .placeholder("Np. problem techniczny, zgłoszenie użytkownika...")
                .required(true)
                .min_length(5)
                .max_length(80);
            let body = CreateInputText::new(InputTextStyle::Paragraph, "body")
                .placeholder("Opisz swoją sprawę, podając wszystkie istotne szczegóły...")
                .required(true)
                .min_length(20)
                .max_length(1000);
            let modal = CreateModal::new(MODAL_ID, "🎫〡Nowe zgłoszenie").components(vec![
                CreateModalComponent::Label(
                    CreateLabel::input_text("📋 Temat zgłoszenia", subject)
                        .description("Krótko określ, czego dotyczy Twoja sprawa."),
                ),
                CreateModalComponent::Label(
                    CreateLabel::input_text("📝 Opis sprawy", body)
                        .description("Opisz sytuację szczegółowo, aby administracja mogła Ci pomóc."),
                ),
            ]);
            if let Err(err) = interaction
                .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                .await
            {
                tracing::error!("[Ticket] Blad modala: {err}");
            }
        })
    }
}

// ---------------------------------------------------------------- modal

fn modal_value(interaction: &ModalInteraction, id: &str) -> Option<String> {
    for component in &interaction.data.components {
        if let ModalComponent::Label(label) = component
            && let LabelComponent::InputText(input) = &label.component
                && input.custom_id.as_str() == id {
                    return Some(input.value.as_str().to_string());
                }
    }
    None
}

fn modal_subject_and_body(interaction: &ModalInteraction) -> (String, String) {
    let subject = modal_value(interaction, "subject")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Zgłoszenie".to_string());
    let body = modal_value(interaction, "body")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Brak opisu".to_string());
    (subject, body)
}

async fn modal_edit_panel(ctx: &Context, interaction: &ModalInteraction, panel: Panel) {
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
        tracing::error!("[Ticket] Blad edycji odpowiedzi: {err}");
    }
}

struct TicketModal;

impl ModalHandler for TicketModal {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ModalInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != MODAL_ID {
                return;
            }
            let Some(guild_id) = interaction.guild_id else {
                return;
            };
            let settings = state().settings();
            let Some(category_id) = settings
                .ticket_category
                .trim()
                .parse::<u64>()
                .ok()
                .map(ChannelId::new)
            else {
                modal_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Kategoria zgłoszeń nie została znaleziona."),
                    true,
                )
                .await;
                return;
            };
            match has_open_ticket(ctx, guild_id, category_id, interaction.user.id).await {
                Err(()) => {
                    modal_reply_panel(
                        ctx,
                        interaction,
                        ui::error("Kategoria zgłoszeń nie została znaleziona."),
                        true,
                    )
                    .await;
                    return;
                }
                Ok(true) => {
                    modal_reply_panel(
                        ctx,
                        interaction,
                        ui::warn("Masz już otwarte zgłoszenie")
                            .text("Zamknij poprzednie zgłoszenie, zanim utworzysz nowe."),
                        true,
                    )
                    .await;
                    return;
                }
                Ok(false) => {}
            }

            let (subject, body) = modal_subject_and_body(interaction);
            let result = interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Defer(
                        CreateInteractionResponseMessage::new().ephemeral(true),
                    ),
                )
                .await;
            crate::utils::interaction::record_response(result.is_ok());
            if let Err(err) = result {
                tracing::error!("[Ticket] Blad defer: {err}");
                return;
            }

            let slug = make_slug(&subject);
            let user_id = interaction.user.id;
            let support_role = settings.support_role.trim().to_string();
            let mut overwrites = vec![
                PermissionOverwrite {
                    allow: Permissions::VIEW_CHANNEL
                        | Permissions::SEND_MESSAGES
                        | Permissions::ATTACH_FILES
                        | Permissions::READ_MESSAGE_HISTORY,
                    deny: Permissions::empty(),
                    kind: PermissionOverwriteType::Member(user_id),
                },
                PermissionOverwrite {
                    allow: Permissions::empty(),
                    deny: Permissions::VIEW_CHANNEL,
                    kind: PermissionOverwriteType::Role(RoleId::new(guild_id.get())),
                },
            ];
            if let Ok(role_raw) = support_role.parse::<u64>() {
                overwrites.push(PermissionOverwrite {
                    allow: Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES,
                    deny: Permissions::empty(),
                    kind: PermissionOverwriteType::Role(RoleId::new(role_raw)),
                });
            }

            let builder = CreateChannel::new(format!("zgloszenie-{slug}"))
                .kind(ChannelType::Text)
                .category(category_id)
                .topic(format!("{TOPIC_PREFIX}{user_id}"))
                .permissions(overwrites);
            let channel = match guild_id.create_channel(&ctx.http, builder).await {
                Ok(channel) => channel,
                Err(err) => {
                    tracing::error!("[Ticket] {err}");
                    modal_edit_panel(
                        ctx,
                        interaction,
                        ui::error(
                            "Nie udało się utworzyć zgłoszenia. Spróbuj ponownie później lub skontaktuj się z administracją.",
                        ),
                    )
                    .await;
                    return;
                }
            };

            let support_mention = if support_role.is_empty() {
                String::new()
            } else {
                format!("<@&{support_role}>")
            };
            let intro = format!(
                "## `🎫`〡{}\n<@{}> {}\n-# Zgłoszenie zostało zarejestrowane. Personel odpowie w tym kanale.",
                crate::ui::trim(&subject, 200),
                user_id.get(),
                support_mention
            );
            let mut action_buttons =
                vec![button(CLOSE_ID, "🔒〡Zamknij zgłoszenie", ButtonStyle::Danger)];
            if !LINK.trim().is_empty() {
                action_buttons.push(link_button(LINK, "🌐〡Strona"));
            }
            let now = Utc::now().timestamp();
            let channel_name = channel.base.name.to_string();
            let user_name = interaction
                .member
                .as_ref()
                .map(|m| m.display_name().to_string())
                .unwrap_or_else(|| interaction.user.display_name().to_string());
            let handle = interaction.user.name.to_string();
            let avatar = crate::utils::images::load_avatar(&avatar_url(&interaction.user)).await;
            let card_subject = subject.clone();
            let card_channel = channel_name.clone();
            let card_name = user_name.clone();
            let card_handle = handle.clone();
            let png = crate::utils::runtime::render(move || {
                render_ticket_card(
                    &card_name,
                    &card_handle,
                    &card_subject,
                    &card_channel,
                    now,
                    avatar.as_ref(),
                )
            })
            .await;
            let mut panel = ui::brand("Zgłoszenie")
                .section(avatar_url(&interaction.user), intro)
                .separator();
            if let Some(png) = png {
                panel = panel.gallery_bytes("ticket.png", png);
            }
            let panel = panel
                .field("`👤`〡Autor", format!("<@{}>", user_id.get()))
                .field("`🕒`〡Utworzono", format!("<t:{now}:f>"))
                .separator()
                .field("`📝`〡Opis sprawy", crate::ui::trim(&body, 1000))
                .buttons(action_buttons)
                .footer();
            if let Err(err) = send_panel_to_channel(ctx, channel.id.widen(), panel).await {
                tracing::error!("[Ticket] {err}");
            }

            let url = format!(
                "https://discord.com/channels/{}/{}",
                guild_id.get(),
                channel.id.get()
            );
            let success = ui::success("Zgłoszenie utworzone")
                .text(format!("`🎫`〡Twój kanał: <#{}>", channel.id.get()))
                .buttons(vec![link_button(url, "➡️〡Przejdź do zgłoszenia")]);
            modal_edit_panel(ctx, interaction, success).await;
            let mut extra = std::collections::HashMap::new();
            extra.insert("subject".to_string(), subject.clone());
            extra.insert("channel.id".to_string(), channel.id.get().to_string());
            crate::events::workflows::trigger_event(
                "TICKET_CREATED",
                &guild_id.get().to_string(),
                &user_id.get().to_string(),
                Some(&channel.id.get().to_string()),
                extra,
            );
        })
    }
}

// ---------------------------------------------------------------- zamykanie zgłoszenia

fn closing_set() -> &'static Mutex<HashSet<u64>> {
    static CLOSING: OnceLock<Mutex<HashSet<u64>>> = OnceLock::new();
    CLOSING.get_or_init(|| Mutex::new(HashSet::new()))
}

fn begin_closing(channel_id: u64) -> bool {
    closing_set()
        .lock()
        .map(|mut set| set.insert(channel_id))
        .unwrap_or(true)
}

fn finish_closing(channel_id: u64) {
    if let Ok(mut set) = closing_set().lock() {
        set.remove(&channel_id);
    }
}

fn render_ticket_card(
    user_name: &str,
    handle: &str,
    subject: &str,
    channel_name: &str,
    created_at: i64,
    avatar: Option<&std::sync::Arc<image::RgbaImage>>,
) -> Vec<u8> {
    use crate::ui::render::{
        composite_pixel, draw_avatar_masked, draw_text_baseline, encode_png, fill_ellipse_blend,
        fill_rounded, fill_rounded_card, rgba, stroke_circle, text_width_baseline,
    };
    use image::Rgba;

    const W: u32 = 1100;
    const H: u32 = 360;

    let pink = crate::ui::colors().brand;
    let sub = rgba(0xC9CCD3, 255);
    let white = Rgba([255, 255, 255, 255]);
    let track = rgba(0x1E1F22, 255);

    let mut img = image::RgbaImage::from_pixel(W, H, Rgba([0, 0, 0, 0]));
    fill_rounded_card(&mut img, W, H, 18, 0x3A2230, 0x24252A, rgba(0xEE266F, 70));

    let decor = rgba(0xFF5C96, 22);
    fill_ellipse_blend(&mut img, 1005.0, 325.0, 75.0, 75.0, decor);
    fill_ellipse_blend(&mut img, 1045.0, 75.0, 35.0, 35.0, decor);

    fill_ellipse_blend(&mut img, 165.0, 180.0, 107.0, 107.0, rgba(0xEE266F, 60));
    fill_ellipse_blend(&mut img, 165.0, 180.0, 88.0, 88.0, track);
    match avatar {
        Some(avatar) => draw_avatar_masked(&mut img, avatar, 77, 92, 176),
        None => {
            let letter = user_name
                .chars()
                .next()
                .map(|ch| ch.to_uppercase().to_string())
                .unwrap_or_else(|| "?".to_string());
            let width = text_width_baseline(84.0, &letter, true) as i32;
            draw_text_baseline(
                &mut img,
                77 + (176 - width) / 2,
                92 + 88 + 30,
                84.0,
                sub,
                &letter,
                true,
            );
        }
    }
    stroke_circle(&mut img, 165.0, 180.0, 95.0, 7.0, rgba(pink, 255));

    let mut dash_y = 30i32;
    while dash_y < H as i32 - 30 {
        fill_rounded(&mut img, 319, dash_y, 2, 8, 1, Rgba([255, 255, 255, 45]));
        dash_y += 18;
    }

    let left = 370;
    draw_text_baseline(
        &mut img,
        left,
        92,
        20.0,
        rgba(pink, 255),
        "Z G Ł O S Z E N I E",
        true,
    );
    let subject_trimmed = trim_pixels(subject, 640, 42.0, true);
    draw_text_baseline(&mut img, left, 158, 42.0, white, &subject_trimmed, true);
    let author = format!(
        "od {}   ·   @{}",
        trim_pixels(user_name, 220, 24.0, false),
        handle
    );
    draw_text_baseline(&mut img, left, 200, 24.0, sub, &author, false);

    let channel_text = format!("#{}", trim_pixels(channel_name, 280, 18.0, true));
    let date_text = DateTime::<Utc>::from_timestamp(created_at, 0)
        .map(|dt| dt.with_timezone(&Warsaw).format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default();
    let channel_width = text_width_baseline(18.0, &channel_text, true) as i32 + 40;
    fill_rounded(
        &mut img,
        left,
        244,
        channel_width as u32,
        36,
        18,
        Rgba([255, 255, 255, 22]),
    );
    let channel_text_w = text_width_baseline(18.0, &channel_text, true) as i32;
    draw_text_baseline(
        &mut img,
        left + (channel_width - channel_text_w) / 2,
        244 + 18 + 6,
        18.0,
        sub,
        &channel_text,
        true,
    );
    let date_x = left + channel_width + 16;
    let date_width = text_width_baseline(18.0, &date_text, true) as i32 + 40;
    fill_rounded(
        &mut img,
        date_x,
        244,
        date_width as u32,
        36,
        18,
        Rgba([255, 255, 255, 22]),
    );
    let date_w = text_width_baseline(18.0, &date_text, true) as i32;
    draw_text_baseline(
        &mut img,
        date_x + (date_width - date_w) / 2,
        244 + 18 + 6,
        18.0,
        sub,
        &date_text,
        true,
    );

    let badge = "OTWARTE";
    let badge_width = text_width_baseline(18.0, badge, true) as i32 + 44;
    let badge_x = W as i32 - 64 - badge_width;
    fill_rounded(
        &mut img,
        badge_x,
        70,
        badge_width as u32,
        36,
        18,
        rgba(0x2F7D57, 220),
    );
    let badge_w = text_width_baseline(18.0, badge, true) as i32;
    draw_text_baseline(
        &mut img,
        badge_x + (badge_width - badge_w) / 2,
        70 + 18 + 6,
        18.0,
        white,
        badge,
        true,
    );
    let _ = composite_pixel;
    encode_png(&img)
}

fn trim_pixels(text: &str, max_width: u32, size: f32, bold: bool) -> String {
    use crate::ui::render::text_width_baseline;
    if text_width_baseline(size, text, bold) <= max_width {
        return text.to_string();
    }
    let mut value: String = text.chars().collect();
    while value.chars().count() > 1
        && text_width_baseline(size, &format!("{value}…"), bold) > max_width
    {
        value.pop();
    }
    format!("{value}…")
}

fn countdown_panel(left: i32) -> Panel {
    ui::brand("Zamykanie zgłoszenia")
        .text(format!("`⏳`〡Kanał zostanie usunięty za **{left} s**."))
}

async fn edit_component_panel(ctx: &Context, interaction: &ComponentInteraction, panel: Panel) {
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
        tracing::error!("[Ticket] Blad edycji odpowiedzi: {err}");
    }
}

async fn abort_close(
    ctx: &Context,
    interaction: &ComponentInteraction,
    channel_raw: u64,
    message: &str,
) {
    finish_closing(channel_raw);
    edit_component_panel(
        ctx,
        interaction,
        ui::error("Nie udało się zamknąć zgłoszenia").text(message),
    )
    .await;
}

fn format_archive_time(unix: i64) -> String {
    match DateTime::<Utc>::from_timestamp(unix, 0) {
        Some(dt) => dt.with_timezone(&Warsaw).format("%d.%m.%Y %H:%M").to_string(),
        None => String::new(),
    }
}

fn collect_component_text(component: &Component, out: &mut Vec<String>) {
    match component {
        Component::TextDisplay(display) => out.push(display.content.as_str().to_string()),
        Component::Section(section) => {
            for child in section.components.iter() {
                if let SectionComponent::TextDisplay(display) = child {
                    out.push(display.content.as_str().to_string());
                }
            }
        }
        Component::Container(container) => {
            for child in container.components.iter() {
                match child {
                    ContainerComponent::TextDisplay(display) => {
                        out.push(display.content.as_str().to_string())
                    }
                    ContainerComponent::Section(section) => {
                        for nested in section.components.iter() {
                            if let SectionComponent::TextDisplay(display) = nested {
                                out.push(display.content.as_str().to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn extract_message_text(message: &Message) -> String {
    let content = message.content.as_str();
    if !content.trim().is_empty() {
        return content.to_string();
    }
    let mut parts = Vec::new();
    for component in message.components.iter() {
        collect_component_text(component, &mut parts);
    }
    parts.join("\n")
}

async fn archive_and_delete(
    ctx: &Context,
    interaction: &ComponentInteraction,
    channel: &serenity::all::GuildChannel,
    channel_raw: u64,
    creator: &str,
) {
    let generic = interaction.channel_id;
    let mut all: Vec<Message> = Vec::new();
    let mut before: Option<MessageId> = None;
    while all.len() < MAX_ARCHIVE_MESSAGES {
        let mut request = GetMessages::new().limit(100);
        if let Some(id) = before {
            request = request.before(id);
        }
        match generic.messages(&ctx.http, request).await {
            Ok(batch) if !batch.is_empty() => {
                let count = batch.len();
                before = batch.last().map(|msg| msg.id);
                all.extend(batch);
                if count < 100 {
                    break;
                }
            }
            Ok(_) => break,
            Err(err) => {
                tracing::error!("[Ticket] {err}");
                abort_close(
                    ctx,
                    interaction,
                    channel_raw,
                    "Nie udało się pobrać historii rozmowy. Kanał nie został usunięty.",
                )
                .await;
                return;
            }
        }
    }

    let mut ordered = all;
    ordered.reverse();

    let channel_name = channel.base.name.as_str().to_string();
    let guild_name = ctx
        .http
        .get_guild(channel.base.guild_id)
        .await
        .map(|guild| guild.name.as_str().to_string())
        .unwrap_or_default();

    let mut archive = String::new();
    archive.push_str(&format!("ARCHIWUM ZGŁOSZENIA: {channel_name}\n"));
    archive.push_str(&format!("AUTOR (ID): {creator}\n"));
    archive.push_str(&format!(
        "ZAMKNIĘTE PRZEZ: {} (ID: {})\n",
        interaction.user.name.as_str(),
        interaction.user.id.get()
    ));
    archive.push_str(&format!("SERWER: {guild_name}\n"));
    archive.push_str(&format!("{}\n\n", "=".repeat(60)));

    for msg in &ordered {
        let mut content = extract_message_text(msg);
        if content.trim().is_empty() && msg.attachments.is_empty() {
            content = "[wiadomość bez tekstu]".to_string();
        }
        let indented = content.replace('\n', "\n    ");
        archive.push_str(&format!(
            "[{}] {}:\n    {}\n",
            format_archive_time(msg.timestamp.unix_timestamp()),
            msg.author.name.as_str(),
            indented
        ));
        for attachment in msg.attachments.iter() {
            archive.push_str(&format!("    [załącznik] {}\n", attachment.url.as_str()));
        }
        archive.push('\n');
    }

    let log_destination = state()
        .settings()
        .log_channel
        .trim()
        .parse::<u64>()
        .ok()
        .map(GenericChannelId::new);
    let Some(log_destination) = log_destination else {
        abort_close(
            ctx,
            interaction,
            channel_raw,
            "Nie znaleziono kanału logów. Kanał zgłoszenia nie został usunięty.",
        )
        .await;
        return;
    };
    if ctx.http.get_channel(log_destination).await.is_err() {
        abort_close(
            ctx,
            interaction,
            channel_raw,
            "Nie znaleziono kanału logów. Kanał zgłoszenia nie został usunięty.",
        )
        .await;
        return;
    }

    let file_name = format!("{channel_name}.txt");
    let author_field = if creator.is_empty() {
        "`nieznany`".to_string()
    } else {
        format!("<@{creator}>")
    };
    let panel = ui::brand("Zgłoszenie zarchiwizowane")
        .field("`🎫`〡Kanał", format!("`#{channel_name}`"))
        .field("`👤`〡Autor", author_field)
        .field("`💬`〡Wiadomości", format!("`{}`", ordered.len()))
        .field("`🔒`〡Zamknął", format!("<@{}>", interaction.user.id.get()))
        .separator()
        .file_display(&file_name)
        .footer()
        .add_file_bytes(&file_name, archive.into_bytes());

    match send_panel_to_channel(ctx, log_destination, panel).await {
        Ok(_) => match generic.delete(&ctx.http, None).await {
            Ok(_) => {
                finish_closing(channel_raw);
                let mut extra = std::collections::HashMap::new();
                extra.insert("channel.id".to_string(), channel_raw.to_string());
                extra.insert("created_by".to_string(), creator.to_string());
                crate::events::workflows::trigger_event(
                    "TICKET_CLOSED",
                    &interaction
                        .guild_id
                        .map(|id| id.get().to_string())
                        .unwrap_or_default(),
                    &interaction.user.id.get().to_string(),
                    Some(&channel_raw.to_string()),
                    extra,
                );
            }
            Err(err) => {
                tracing::error!("[Ticket] {err}");
                abort_close(
                    ctx,
                    interaction,
                    channel_raw,
                    "Archiwum zapisane, ale nie udało się usunąć kanału.",
                )
                .await;
            }
        },
        Err(err) => {
            tracing::error!("[Ticket] {err}");
            abort_close(
                ctx,
                interaction,
                channel_raw,
                "Nie udało się wysłać archiwum. Kanał nie został usunięty.",
            )
            .await;
        }
    }
}

struct CloseButton;

impl ButtonHandler for CloseButton {
    fn handle<'a>(
        &'a self,
        ctx: &'a Context,
        interaction: &'a ComponentInteraction,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let id = interaction.data.custom_id.as_str();
            if id != CLOSE_ID && id != CONFIRM_ID {
                return;
            }
            let Some(guild_id) = interaction.guild_id else {
                return;
            };
            let Some(member) = interaction.member.as_deref() else {
                return;
            };
            let channel_id = interaction.channel_id.expect_channel();
            let channel = match channel_id.to_guild_channel(&ctx.http, Some(guild_id)).await {
                Ok(channel) => channel,
                Err(_) => {
                    component_reply_panel(
                        ctx,
                        interaction,
                        ui::error("To nie jest kanał zgłoszenia."),
                        true,
                    )
                    .await;
                    return;
                }
            };
            let Some(topic) = channel
                .topic
                .as_ref()
                .map(|topic| topic.as_str().to_string())
                .filter(|topic| topic.starts_with(TOPIC_PREFIX))
            else {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("To nie jest kanał zgłoszenia."),
                    true,
                )
                .await;
                return;
            };

            let settings = state().settings();
            let is_admin = member
                .permissions
                .is_some_and(|perms| perms.contains(Permissions::ADMINISTRATOR));
            let is_support = settings
                .support_role
                .trim()
                .parse::<u64>()
                .ok()
                .is_some_and(|role_raw| {
                    member.roles.iter().any(|role_id| role_id.get() == role_raw)
                });
            let creator = creator_id(&topic).unwrap_or("").to_string();
            let is_creator = creator == interaction.user.id.get().to_string();

            if !(is_admin || is_support || is_creator) {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Brak uprawnień")
                        .text("Zgłoszenie może zamknąć jego autor lub personel."),
                    true,
                )
                .await;
                return;
            }

            if id == CLOSE_ID {
                let panel = ui::warn("Zamknięcie zgłoszenia")
                    .text("`🗑️`〡Kanał zostanie usunięty, a zapis rozmowy trafi do archiwum.\n-# Tej operacji nie można cofnąć.")
                    .buttons(vec![button(
                        CONFIRM_ID,
                        "🔒〡Potwierdź zamknięcie",
                        ButtonStyle::Danger,
                    )]);
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            }

            if !interaction
                .app_permissions
                .contains(Permissions::MANAGE_CHANNELS)
            {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Bot nie ma uprawnienia do usuwania tego kanału."),
                    true,
                )
                .await;
                return;
            }

            let channel_raw = channel_id.get();
            if !begin_closing(channel_raw) {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::warn("To zgłoszenie jest już zamykane."),
                    true,
                )
                .await;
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
            if let Err(err) = result {
                tracing::error!("[Ticket] Blad defer: {err}");
                finish_closing(channel_raw);
                return;
            }

            edit_component_panel(ctx, interaction, countdown_panel(COUNTDOWN_SECONDS)).await;
            for left in (1..=COUNTDOWN_SECONDS - 1).rev() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                edit_component_panel(ctx, interaction, countdown_panel(left)).await;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            edit_component_panel(
                ctx,
                interaction,
                ui::brand("Zamykanie zgłoszenia").text("`📦`〡Archiwizuję rozmowę..."),
            )
            .await;

            archive_and_delete(ctx, interaction, &channel, channel_raw, &creator).await;
        })
    }
}

// ---------------------------------------------------------------- rejestracje

inventory::submit! {
    CommandRegistration {
        create: || Box::new(TicketCommand),
    }
}

inventory::submit! {
    CommandRegistration {
        create: || Box::new(AddUserCommand),
    }
}

inventory::submit! {
    ButtonRegistration {
        key: OPEN_ID,
        create: || Box::new(TicketButton),
    }
}

inventory::submit! {
    ButtonRegistration {
        key: CLOSE_ID,
        create: || Box::new(CloseButton),
    }
}

inventory::submit! {
    ButtonRegistration {
        key: CONFIRM_ID,
        create: || Box::new(CloseButton),
    }
}

inventory::submit! {
    ModalRegistration {
        key: MODAL_ID,
        create: || Box::new(TicketModal),
    }
}
