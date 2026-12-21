use serde_json::Value;
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context,
    CreateActionRow, CreateButton, CreateCommand, CreateCommandOption, CreateComponent,
    CreateInputText, CreateInteractionResponse, CreateLabel, CreateModal, CreateModalComponent,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption, EditMessage, GenericChannelId,
    Http, InputTextStyle, LabelComponent, MessageFlags, MessageId, ModalComponent, ModalInteraction,
    Permissions,
};

use crate::core::{
    BoxFuture, ButtonHandler, ButtonRegistration, CommandRegistration, ModalHandler,
    ModalRegistration, SlashCommand,
};
use crate::models::Announcement;
use crate::state::state;
use crate::ui::{self, Panel, trim};
use crate::utils::interaction::{
    actor_name, component_reply_panel, is_admin, modal_reply_panel, reply_panel, string_option,
};

struct BroadcastCommand;

impl SlashCommand for BroadcastCommand {
    fn build(&self) -> CreateCommand<'static> {
        CreateCommand::new("broadcast")
            .description("Wyślij ogłoszenie administracji na Discordzie (Admin)")
            .add_option(
                CreateCommandOption::new(CommandOptionType::String, "wiadomosc", "Treść ogłoszenia")
                    .required(true),
            )
    }

    fn run<'a>(&'a self, ctx: &'a Context, command: &'a CommandInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            handle_broadcast(ctx, command).await;
        })
    }
}

inventory::submit! {
    CommandRegistration { create: || Box::new(BroadcastCommand) }
}

fn build_panel(text: &str, author: &str, with_edit: bool) -> Panel {
    let mut panel = ui::warn("Ogłoszenie")
        .text(trim(text, 3000))
        .small(format!("Opublikował {author}"))
        .footer();
    if with_edit {
        panel = panel.buttons(vec![ui::button(
            "broadcast_edit",
            "Edytuj",
            ButtonStyle::Secondary,
        )]);
    }
    panel
}

async fn handle_broadcast(ctx: &Context, command: &CommandInteraction) {
    if !is_admin(command) {
        reply_panel(ctx, command, ui::error("Brak uprawnień.").footer(), true).await;
        return;
    }
    let Some(text) = string_option(command, "wiadomosc") else {
        return;
    };
    let author = actor_name(command);
    let panel = build_panel(&text, &author, true);
    reply_panel(ctx, command, panel, false).await;

    let message_id = match command.get_response(&ctx.http).await {
        Ok(message) => message.id.to_string(),
        Err(err) => {
            tracing::error!("[Broadcast] Nie udało się pobrać wiadomości ogłoszenia: {err}");
            return;
        }
    };
    let channel_key = command.channel_id.to_string();
    let state = state();
    state.broadcasts.write(|map| {
        map.insert(
            channel_key,
            Announcement {
                message_id,
                text: text.clone(),
                spec: String::new(),
                panel: true,
            },
        );
    });
    state.broadcasts.save();
}

fn is_admin_component(interaction: &ComponentInteraction) -> bool {
    interaction.app_permissions.contains(Permissions::ADMINISTRATOR)
        || interaction
            .member
            .as_ref()
            .and_then(|member| member.permissions)
            .is_some_and(|permissions| permissions.contains(Permissions::ADMINISTRATOR))
}

struct BroadcastEditButton;

impl ButtonHandler for BroadcastEditButton {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ComponentInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != "broadcast_edit" {
                return;
            }
            if !is_admin_component(interaction) {
                component_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Brak uprawnień.").footer(),
                    true,
                )
                .await;
                return;
            }
            let channel_key = interaction.channel_id.to_string();
            let announcement = state()
                .broadcasts
                .read(|map| map.get(&channel_key).cloned());
            let Some(announcement) = announcement else {
                let panel = ui::error("Brak ogłoszenia do edycji")
                    .text("Najpierw wyślij ogłoszenie komendą `/broadcast`.")
                    .footer();
                component_reply_panel(ctx, interaction, panel, true).await;
                return;
            };

            let input = CreateInputText::new(InputTextStyle::Paragraph, "new_text")
                .value(trim(&announcement.text, 2000))
                .max_length(2000)
                .required(true);
            let modal = CreateModal::new("broadcast_modal", "Edycja ogłoszenia").components(vec![
                CreateModalComponent::Label(CreateLabel::input_text(
                    "Nowa treść ogłoszenia",
                    input,
                )),
            ]);
            if let Err(err) = interaction
                .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                .await
            {
                tracing::error!("[Broadcast] Nie udało się otworzyć modala: {err}");
            }
        })
    }
}

inventory::submit! {
    ButtonRegistration { key: "broadcast_edit", create: || Box::new(BroadcastEditButton) }
}

fn extract_modal_value(interaction: &ModalInteraction, key: &str) -> Option<String> {
    for component in &interaction.data.components {
        if let ModalComponent::Label(label) = component
            && let LabelComponent::InputText(input) = &label.component
                && input.custom_id.as_str() == key {
                    return Some(input.value.as_str().to_string());
                }
    }
    None
}

async fn edit_channel_panel(
    http: &Http,
    channel_id: GenericChannelId,
    message_id: MessageId,
    panel: Panel,
) -> Result<(), serenity::Error> {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut edit = EditMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        let mut attachments = serenity::all::EditAttachments::new();
        for file in files {
            attachments = attachments.add(file);
        }
        edit = edit.attachments(attachments);
    }
    channel_id.edit_message(http, message_id, edit).await.map(|_| ())
}

struct BroadcastModal;

impl ModalHandler for BroadcastModal {
    fn handle<'a>(&'a self, ctx: &'a Context, interaction: &'a ModalInteraction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if interaction.data.custom_id.as_str() != "broadcast_modal" {
                return;
            }
            let Some(new_text) = extract_modal_value(interaction, "new_text") else {
                return;
            };
            let channel_key = interaction.channel_id.to_string();
            let announcement = state()
                .broadcasts
                .read(|map| map.get(&channel_key).cloned());
            let Some(announcement) = announcement else {
                modal_reply_panel(
                    ctx,
                    interaction,
                    ui::error("Nie znaleziono ogłoszenia.").footer(),
                    true,
                )
                .await;
                return;
            };
            let Ok(message_id) = announcement.message_id.parse::<MessageId>() else {
                state().broadcasts.write(|map| {
                    map.remove(&channel_key);
                });
                state().broadcasts.save();
                let panel = ui::error("Nie znaleziono ogłoszenia")
                    .text("Wiadomość została prawdopodobnie usunięta.")
                    .footer();
                modal_reply_panel(ctx, interaction, panel, true).await;
                return;
            };

            let author = interaction
                .member
                .as_ref()
                .map(|member| member.display_name().to_string())
                .unwrap_or_else(|| interaction.user.display_name().to_string());
            let panel = build_panel(&new_text, &author, true);
            match edit_channel_panel(&ctx.http, interaction.channel_id, message_id, panel).await {
                Ok(()) => {
                    let state = state();
                    state.broadcasts.write(|map| {
                        if let Some(item) = map.get_mut(&channel_key) {
                            item.text = new_text;
                            item.spec.clear();
                            item.panel = true;
                        }
                    });
                    state.broadcasts.save();
                    modal_reply_panel(
                        ctx,
                        interaction,
                        ui::success("Ogłoszenie zaktualizowane.").footer(),
                        true,
                    )
                    .await;
                }
                Err(err) => {
                    if ctx
                        .http
                        .get_message(interaction.channel_id, message_id)
                        .await
                        .is_err()
                    {
                        let state = state();
                        state.broadcasts.write(|map| {
                            map.remove(&channel_key);
                        });
                        state.broadcasts.save();
                        let panel = ui::error("Nie znaleziono ogłoszenia")
                            .text("Wiadomość została prawdopodobnie usunięta.")
                            .footer();
                        modal_reply_panel(ctx, interaction, panel, true).await;
                    } else {
                        let panel = ui::error("Nie udało się zaktualizować ogłoszenia")
                            .text(trim(&err.to_string(), 500))
                            .footer();
                        modal_reply_panel(ctx, interaction, panel, true).await;
                    }
                }
            }
        })
    }
}

inventory::submit! {
    ModalRegistration { key: "broadcast_modal", create: || Box::new(BroadcastModal) }
}

fn spec_str(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(|item| match item {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

fn valid_url(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return false;
    }
    let lower = trimmed.to_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn spec_button(spec: &Value, component_index: usize, button_index: usize) -> Option<CreateButton<'static>> {
    let label = trim(
        &spec_str(spec, "label").unwrap_or_else(|| "Przycisk".to_string()),
        80,
    );
    let style = spec_str(spec, "style").unwrap_or_default().to_lowercase();
    let url = spec_str(spec, "url").unwrap_or_default();
    if style == "link" {
        if !valid_url(&url) {
            return None;
        }
        let mut button = CreateButton::new_link(url).label(label);
        if spec.get("disabled").and_then(Value::as_bool).unwrap_or(false) {
            button = button.disabled(true);
        }
        return Some(button);
    }
    let custom_id = spec_str(spec, "customId")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("webmsg:btn:{component_index}:{button_index}"));
    let button_style = match style.as_str() {
        "primary" => ButtonStyle::Primary,
        "success" => ButtonStyle::Success,
        "danger" => ButtonStyle::Danger,
        _ => ButtonStyle::Secondary,
    };
    let mut button = CreateButton::new(custom_id)
        .label(label)
        .style(button_style);
    if spec.get("disabled").and_then(Value::as_bool).unwrap_or(false) {
        button = button.disabled(true);
    }
    Some(button)
}

/// Renderuje specyfikacje Components V2 z dashboardu (tekst/przyciski/select/sekcje/galerie).
pub fn render_spec_panel(spec: &Value, source: &str, with_edit_button: bool) -> Panel {
    let color = spec
        .get("accentColor")
        .and_then(Value::as_str)
        .map(|value| ui::parse_color(value, 0xEE266F))
        .unwrap_or(0xEE266F);
    let mut panel = Panel::new("", color);
    let mut count = 0usize;

    if let Some(components) = spec.get("components").and_then(Value::as_array) {
        for element in components {
            if count >= 30 {
                break;
            }
            if !element.is_object() {
                continue;
            }
            count += 1;
            let kind = spec_str(element, "type")
                .unwrap_or_default()
                .to_lowercase();
            match kind.as_str() {
                "text" => {
                    let content = trim(&spec_str(element, "content").unwrap_or_default(), 4000);
                    if !content.trim().is_empty() {
                        panel = panel.text(content);
                    }
                }
                "separator" => {
                    let divider = element
                        .get("divider")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    let large = spec_str(element, "spacing")
                        .map(|spacing| spacing.eq_ignore_ascii_case("large"))
                        .unwrap_or(false);
                    panel = match (divider, large) {
                        (true, true) => panel.large_separator(),
                        (true, false) => panel.separator(),
                        (false, true) => panel.large_spacing(),
                        (false, false) => panel.spacing(),
                    };
                }
                "section" => {
                    let content = trim(&spec_str(element, "content").unwrap_or_default(), 3000);
                    if content.trim().is_empty() {
                        continue;
                    }
                    let thumbnail = spec_str(element, "thumbnail").unwrap_or_default();
                    if valid_url(&thumbnail) {
                        let description =
                            spec_str(element, "thumbnailDescription").unwrap_or_default();
                        panel = if description.trim().is_empty() {
                            panel.section(thumbnail, content)
                        } else {
                            panel.section_with_description(
                                thumbnail,
                                trim(&description, 100),
                                content,
                            )
                        };
                    } else {
                        panel = panel.text(content);
                    }
                }
                "gallery" => {
                    let mut urls: Vec<String> = Vec::new();
                    if let Some(items) = element.get("items").and_then(Value::as_array) {
                        for item in items {
                            if urls.len() >= 10 {
                                break;
                            }
                            let url = match item {
                                Value::String(text) => text.clone(),
                                Value::Object(_) => {
                                    spec_str(item, "url").unwrap_or_default()
                                }
                                _ => continue,
                            };
                            if valid_url(&url) {
                                urls.push(url);
                            }
                        }
                    }
                    if !urls.is_empty() {
                        panel = panel.images(&urls);
                    }
                }
                "buttons" => {
                    let mut buttons = Vec::new();
                    if let Some(items) = element.get("buttons").and_then(Value::as_array) {
                        for (index, item) in items.iter().enumerate() {
                            if buttons.len() >= 5 {
                                break;
                            }
                            if item.is_object()
                                && let Some(button) = spec_button(item, count, index) {
                                    buttons.push(button);
                                }
                        }
                    }
                    if !buttons.is_empty() {
                        panel = panel.buttons(buttons);
                    }
                }
                "select" => {
                    let mut options = Vec::new();
                    if let Some(items) = element.get("options").and_then(Value::as_array) {
                        for item in items {
                            if options.len() >= 25 {
                                break;
                            }
                            if !item.is_object() {
                                continue;
                            }
                            let label = trim(&spec_str(item, "label").unwrap_or_default(), 100);
                            let raw_value = spec_str(item, "value").unwrap_or_else(|| label.clone());
                            let option_value = trim(&raw_value, 100);
                            if label.trim().is_empty() || option_value.trim().is_empty() {
                                continue;
                            }
                            let mut option =
                                CreateSelectMenuOption::new(label, option_value);
                            let description = spec_str(item, "description").unwrap_or_default();
                            if !description.trim().is_empty() {
                                option = option.description(trim(&description, 100));
                            }
                            options.push(option);
                        }
                    }
                    if !options.is_empty() {
                        let custom_id = spec_str(element, "customId")
                            .filter(|value| !value.trim().is_empty())
                            .unwrap_or_else(|| format!("webmsg:sel:{count}"));
                        let placeholder = trim(
                            &spec_str(element, "placeholder")
                                .unwrap_or_else(|| "Wybierz opcję".to_string()),
                            150,
                        );
                        let menu = CreateSelectMenu::new(
                            custom_id,
                            CreateSelectMenuKind::String {
                                options: options.into(),
                            },
                        )
                        .placeholder(placeholder);
                        panel = panel.row(CreateActionRow::SelectMenu(menu));
                    }
                }
                _ => {}
            }
        }
    }

    if !source.is_empty()
        && spec
            .get("panelNotice")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        panel = panel.small(trim(source, 200));
    }
    if with_edit_button
        && spec
            .get("editButton")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    {
        panel = panel.buttons(vec![ui::button(
            "broadcast_edit",
            "Edytuj",
            ButtonStyle::Secondary,
        )]);
    }
    panel
}

/// Publikuje ogłoszenie z pelnej specyfikacji Components V2 i zapisuje je per kanal.
pub async fn publish_spec_announcement(
    http: &Http,
    channel_id: GenericChannelId,
    spec_json: &str,
    author: &str,
) -> Result<MessageId, String> {
    let spec: Value = serde_json::from_str(spec_json).map_err(|err| err.to_string())?;
    let source = format!("Wysłano z panelu Pookie-chan · {author}");
    let mut panel = render_spec_panel(&spec, &source, true);
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = serenity::all::CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        message = message.files(files);
    }
    let sent = channel_id
        .send_message(http, message)
        .await
        .map_err(|err| err.to_string())?;
    let state = state();
    state.broadcasts.write(|map| {
        map.insert(
            channel_id.to_string(),
            Announcement {
                message_id: sent.id.to_string(),
                text: String::new(),
                spec: spec_json.to_string(),
                panel: true,
            },
        );
    });
    state.broadcasts.save();
    Ok(sent.id)
}
