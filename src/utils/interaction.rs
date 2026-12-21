use serenity::all::{
    CommandDataOption, CommandDataOptionValue, CommandInteraction, ComponentInteraction, Context,
    CreateAttachment, CreateComponent, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, EditAttachments,
    EditInteractionResponse, Interaction, Member, MessageFlags, ModalInteraction, Permissions,
    User,
};

use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::ui::Panel;

tokio::task_local! {
    static RESPONSE_START: Instant;
}

pub async fn with_response_timer<F: std::future::Future>(future: F) -> F::Output {
    RESPONSE_START.scope(Instant::now(), future).await
}

pub fn record_response(ok: bool) {
    let _ = RESPONSE_START.try_with(|start| {
        let metrics = crate::metrics::metrics();
        metrics.interaction_response.record(start.elapsed());
        if !ok {
            metrics
                .interaction_response_errors
                .fetch_add(1, Ordering::Relaxed);
        }
    });
}

pub fn option<'a>(command: &'a CommandInteraction, name: &str) -> Option<&'a CommandDataOption> {
    find_option(&command.data.options, name)
}

fn find_option<'a>(options: &'a [CommandDataOption], name: &str) -> Option<&'a CommandDataOption> {
    for opt in options {
        if opt.name == name {
            return Some(opt);
        }
        match &opt.value {
            CommandDataOptionValue::SubCommand(items)
            | CommandDataOptionValue::SubCommandGroup(items) => {
                if let Some(found) = find_option(items, name) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn subcommand(command: &CommandInteraction) -> Option<(&str, &[CommandDataOption])> {
    for opt in &command.data.options {
        match &opt.value {
            CommandDataOptionValue::SubCommand(items) => return Some((opt.name.as_str(), items)),
            CommandDataOptionValue::SubCommandGroup(group) => {
                if let Some(first) = group.first()
                    && let CommandDataOptionValue::SubCommand(items) = &first.value
                {
                    return Some((first.name.as_str(), items));
                }
            }
            _ => {}
        }
    }
    None
}

pub fn subcommand_group(command: &CommandInteraction) -> Option<&str> {
    for opt in &command.data.options {
        if let CommandDataOptionValue::SubCommandGroup(_) = &opt.value {
            return Some(opt.name.as_str());
        }
    }
    None
}

pub fn string_option(command: &CommandInteraction, name: &str) -> Option<String> {
    option(command, name).and_then(|opt| match &opt.value {
        CommandDataOptionValue::String(value) => Some(value.to_string()),
        _ => None,
    })
}

pub fn integer_option(command: &CommandInteraction, name: &str) -> Option<i64> {
    option(command, name).and_then(|opt| match &opt.value {
        CommandDataOptionValue::Integer(value) => Some(*value),
        _ => None,
    })
}

pub fn boolean_option(command: &CommandInteraction, name: &str) -> Option<bool> {
    option(command, name).and_then(|opt| match &opt.value {
        CommandDataOptionValue::Boolean(value) => Some(*value),
        _ => None,
    })
}

pub fn user_option(command: &CommandInteraction, name: &str) -> Option<User> {
    let opt = option(command, name)?;
    let id = match &opt.value {
        CommandDataOptionValue::User(id) => *id,
        _ => return None,
    };
    command.data.resolved.users.get(&id).cloned()
}

pub fn user_option_id(command: &CommandInteraction, name: &str) -> Option<serenity::all::UserId> {
    option(command, name).and_then(|opt| match &opt.value {
        CommandDataOptionValue::User(id) => Some(*id),
        _ => None,
    })
}

pub fn member_option<'a>(command: &'a CommandInteraction, name: &str) -> Option<&'a Member> {
    let id = user_option_id(command, name)?;
    let member = command.member.as_deref()?;
    (member.user.id == id).then_some(member)
}

pub fn actor_id(command: &CommandInteraction) -> &serenity::all::UserId {
    if let Some(member) = &command.member {
        &member.user.id
    } else {
        &command.user.id
    }
}

pub fn actor_member(command: &CommandInteraction) -> Option<&Member> {
    command.member.as_deref()
}

pub fn actor_name(command: &CommandInteraction) -> String {
    if let Some(member) = &command.member {
        member.display_name().to_string()
    } else {
        command.user.display_name().to_string()
    }
}

pub fn is_admin(command: &CommandInteraction) -> bool {
    command.app_permissions.contains(Permissions::ADMINISTRATOR)
        || command.member.as_ref().is_some_and(|m| {
            m.permissions
                .is_some_and(|p| p.contains(Permissions::ADMINISTRATOR))
        })
}

pub fn has_permission(command: &CommandInteraction, permission: Permissions) -> bool {
    command.app_permissions.contains(permission)
        || command.app_permissions.contains(Permissions::ADMINISTRATOR)
        || command
            .member
            .as_ref()
            .and_then(|m| m.permissions)
            .is_some_and(|p| p.contains(permission) || p.contains(Permissions::ADMINISTRATOR))
}

pub fn avatar_url(user: &User) -> String {
    user.avatar_url()
        .unwrap_or_else(|| user.default_avatar_url())
}

pub fn member_avatar(member: &Member) -> String {
    member
        .avatar_url()
        .unwrap_or_else(|| avatar_url(&member.user))
}

pub async fn reply_panel(
    ctx: &Context,
    command: &CommandInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = CreateInteractionResponseMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)])
        .ephemeral(ephemeral);
    if !files.is_empty() {
        message = message.files(files);
    }
    let result = command
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await;
    record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Interaction] Blad odpowiedzi: {err}");
    }
}

pub async fn reply_ephemeral_error(ctx: &Context, command: &CommandInteraction, text: &str) {
    reply_panel(
        ctx,
        command,
        crate::ui::error("Blad").text(text).footer(),
        true,
    )
    .await;
}

pub async fn defer(ctx: &Context, command: &CommandInteraction, ephemeral: bool) {
    let msg = CreateInteractionResponseMessage::new().ephemeral(ephemeral);
    let result = command
        .create_response(&ctx.http, CreateInteractionResponse::Defer(msg))
        .await;
    record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Interaction] Blad defer: {err}");
    }
}

pub async fn edit_panel(ctx: &Context, command: &CommandInteraction, panel: Panel) {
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
    if let Err(err) = command.edit_response(&ctx.http, edit).await {
        tracing::error!("[Interaction] Blad edycji odpowiedzi: {err}");
    }
}

pub async fn followup_panel(
    ctx: &Context,
    command: &CommandInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut msg = CreateInteractionResponseFollowup::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)])
        .ephemeral(ephemeral);
    if !files.is_empty() {
        msg = msg.files(files);
    }
    if let Err(err) = command.create_followup(&ctx.http, msg).await {
        tracing::error!("[Interaction] Blad followup: {err}");
    }
}

pub async fn component_reply_panel(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = CreateInteractionResponseMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)])
        .ephemeral(ephemeral);
    if !files.is_empty() {
        message = message.files(files);
    }
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await;
    record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Component] Blad odpowiedzi: {err}");
    }
}

pub async fn component_defer(ctx: &Context, interaction: &ComponentInteraction) {
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await;
    record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Component] defer: {err}");
    }
}

pub async fn component_update_panel(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: Panel,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut edit = serenity::all::EditInteractionResponse::new()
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
        tracing::error!("[Component] Blad edycji: {err}");
    }
}

pub async fn modal_reply_panel(
    ctx: &Context,
    interaction: &ModalInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = CreateInteractionResponseMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)])
        .ephemeral(ephemeral);
    if !files.is_empty() {
        message = message.files(files);
    }
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await;
    record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Modal] Blad odpowiedzi: {err}");
    }
}

pub async fn send_panel_to_channel(
    ctx: &Context,
    channel_id: serenity::all::GenericChannelId,
    panel: Panel,
) -> Result<serenity::all::Message, serenity::Error> {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut msg = serenity::all::CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)]);
    if !files.is_empty() {
        msg = msg.files(files);
    }
    channel_id.send_message(&ctx.http, msg).await
}

pub async fn respond_autocomplete(
    ctx: &Context,
    command: &CommandInteraction,
    choices: Vec<(String, String)>,
) {
    let choices: Vec<serenity::all::AutocompleteChoice<'static>> = choices
        .into_iter()
        .take(25)
        .map(|(name, value)| serenity::all::AutocompleteChoice::new(name, value))
        .collect();
    let response = CreateInteractionResponse::Autocomplete(
        serenity::all::CreateAutocompleteResponse::new().set_choices(choices),
    );
    let result = command.create_response(&ctx.http, response).await;
    record_response(result.is_ok());
    if let Err(err) = result {
        tracing::error!("[Autocomplete] Blad odpowiedzi: {err}");
    }
}

pub fn autocomplete_query(command: &CommandInteraction) -> String {
    command
        .data
        .autocomplete()
        .map(|option| option.value.to_string())
        .unwrap_or_default()
}

#[allow(dead_code)]
pub fn attachment(filename: &str, data: Vec<u8>) -> CreateAttachment<'static> {
    CreateAttachment::bytes(data, filename.to_string())
}

fn overloaded_panel() -> Panel {
    crate::ui::error("Bot jest przeciążony")
        .text("Zbyt wiele równoczesnych interakcji. Spróbuj ponownie za chwilę.")
        .footer()
}

pub async fn reply_overloaded(ctx: &Context, interaction: &Interaction) {
    match interaction {
        Interaction::Command(command) => {
            reply_panel(ctx, command, overloaded_panel(), true).await;
        }
        Interaction::Component(component) => {
            component_reply_panel(ctx, component, overloaded_panel(), true).await;
        }
        Interaction::Modal(modal) => {
            modal_reply_panel(ctx, modal, overloaded_panel(), true).await;
        }
        Interaction::Autocomplete(command) => {
            respond_autocomplete(ctx, command, Vec::new()).await;
        }
        _ => {}
    }
}
