use serenity::all::{
    CommandDataOption, CommandDataOptionValue, CommandInteraction, ComponentInteraction, Context,
    CreateAttachment, CreateComponent, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateModal,
    EditAttachments, EditInteractionResponse, Interaction, Member, Message, MessageFlags,
    ModalInteraction, Permissions, User,
};

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::ui::Panel;
use crate::utils::responder::{self, InteractionKind, ResponseState};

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

fn complete(
    interaction_id: u64,
    actor: &'static str,
    action: &'static str,
    result: Result<(), serenity::Error>,
) -> bool {
    let ok = result.is_ok();
    responder::finish(interaction_id, actor, action, &result);
    record_response(ok);
    ok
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

fn panel_message(panel: Panel, ephemeral: bool) -> CreateInteractionResponseMessage<'static> {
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
    message
}

fn panel_edit(panel: Panel) -> EditInteractionResponse<'static> {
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
    edit
}

fn panel_followup(panel: Panel, ephemeral: bool) -> CreateInteractionResponseFollowup<'static> {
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
    msg
}

pub async fn reply_panel(
    ctx: &Context,
    command: &CommandInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let id = command.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Command,
        "reply_panel",
        "initial_response",
        ResponseState::Responded,
    ) {
        return;
    }
    let message = panel_message(panel, ephemeral);
    let result = command
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await
        .map(|_| ());
    complete(id, "reply_panel", "initial_response", result);
}

pub async fn reply_raw(
    ctx: &Context,
    command: &CommandInteraction,
    message: CreateInteractionResponseMessage<'static>,
    ephemeral_note: &'static str,
) -> bool {
    let id = command.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Command,
        ephemeral_note,
        "initial_response",
        ResponseState::Responded,
    ) {
        return false;
    }
    let result = command
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await
        .map(|_| ());
    complete(id, ephemeral_note, "initial_response", result)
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
    let id = command.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Command,
        "defer",
        "defer",
        ResponseState::Deferred,
    ) {
        return;
    }
    let msg = CreateInteractionResponseMessage::new().ephemeral(ephemeral);
    let result = command
        .create_response(&ctx.http, CreateInteractionResponse::Defer(msg))
        .await
        .map(|_| ());
    complete(id, "defer", "defer", result);
}

pub async fn edit_panel_message(
    ctx: &Context,
    command: &CommandInteraction,
    panel: Panel,
) -> Option<Message> {
    let id = command.id.get();
    if !responder::allow_edit_or_followup(
        id,
        InteractionKind::Command,
        "edit_panel",
        "edit_original",
    ) {
        return None;
    }
    let edit = panel_edit(panel);
    match command.edit_response(&ctx.http, edit).await {
        Ok(message) => {
            let result: Result<(), serenity::Error> = Ok(());
            responder::finish(id, "edit_panel", "edit_original", &result);
            record_response(true);
            Some(message)
        }
        Err(error) => {
            let result = Err(error);
            responder::finish(id, "edit_panel", "edit_original", &result);
            record_response(false);
            None
        }
    }
}

pub async fn edit_panel(ctx: &Context, command: &CommandInteraction, panel: Panel) {
    let _ = edit_panel_message(ctx, command, panel).await;
}

pub async fn followup_panel(
    ctx: &Context,
    command: &CommandInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let id = command.id.get();
    if !responder::allow_edit_or_followup(
        id,
        InteractionKind::Command,
        "followup_panel",
        "followup",
    ) {
        return;
    }
    let msg = panel_followup(panel, ephemeral);
    let result = command.create_followup(&ctx.http, msg).await.map(|_| ());
    complete(id, "followup_panel", "followup", result);
}

pub async fn component_reply_panel(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let id = interaction.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Component,
        "component_reply_panel",
        "initial_response",
        ResponseState::Responded,
    ) {
        return;
    }
    let message = panel_message(panel, ephemeral);
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await
        .map(|_| ());
    complete(id, "component_reply_panel", "initial_response", result);
}

pub async fn component_defer(ctx: &Context, interaction: &ComponentInteraction) {
    let id = interaction.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Component,
        "component_defer",
        "defer_update",
        ResponseState::Deferred,
    ) {
        return;
    }
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await
        .map(|_| ());
    complete(id, "component_defer", "defer_update", result);
}

/// Defer a component interaction as a new (usually ephemeral) message instead
/// of replacing the original message. This is used by reroll so that the
/// original card remains untouched and purchasable.
pub async fn component_defer_message(
    ctx: &Context,
    interaction: &ComponentInteraction,
    ephemeral: bool,
) {
    let id = interaction.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Component,
        "component_defer_message",
        "defer_ephemeral",
        ResponseState::Deferred,
    ) {
        return;
    }
    let msg = CreateInteractionResponseMessage::new().ephemeral(ephemeral);
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Defer(msg))
        .await
        .map(|_| ());
    complete(id, "component_defer_message", "defer_ephemeral", result);
}

pub async fn component_update_panel_message(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: Panel,
) -> Option<Message> {
    let id = interaction.id.get();
    if responder::response_state(id) == ResponseState::Unacknowledged {
        if !responder::begin_initial(
            id,
            InteractionKind::Component,
            "component_update_panel",
            "update_message",
            ResponseState::Updated,
        ) {
            return None;
        }
        let message = panel_message(panel, false);
        let result = interaction
            .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(message))
            .await
            .map(|_| ());
        complete(id, "component_update_panel", "update_message", result);
        return None;
    }
    if !responder::allow_edit_or_followup(
        id,
        InteractionKind::Component,
        "component_update_panel",
        "edit_original",
    ) {
        return None;
    }
    let edit = panel_edit(panel);
    match interaction.edit_response(&ctx.http, edit).await {
        Ok(message) => {
            let result: Result<(), serenity::Error> = Ok(());
            responder::finish(id, "component_update_panel", "edit_original", &result);
            record_response(true);
            Some(message)
        }
        Err(error) => {
            let result = Err(error);
            responder::finish(id, "component_update_panel", "edit_original", &result);
            record_response(false);
            None
        }
    }
}

pub async fn component_update_panel(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: Panel,
) {
    let _ = component_update_panel_message(ctx, interaction, panel).await;
}

pub async fn component_followup_panel(
    ctx: &Context,
    interaction: &ComponentInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let id = interaction.id.get();
    if !responder::allow_edit_or_followup(
        id,
        InteractionKind::Component,
        "component_followup_panel",
        "followup",
    ) {
        return;
    }
    let msg = panel_followup(panel, ephemeral);
    let result = interaction
        .create_followup(&ctx.http, msg)
        .await
        .map(|_| ());
    complete(id, "component_followup_panel", "followup", result);
}

pub async fn modal_update_panel(ctx: &Context, interaction: &ModalInteraction, panel: Panel) {
    let id = interaction.id.get();
    if responder::response_state(id) == ResponseState::Unacknowledged {
        if !responder::begin_initial(
            id,
            InteractionKind::Modal,
            "modal_update_panel",
            "update_message",
            ResponseState::Updated,
        ) {
            return;
        }
        let message = panel_message(panel, false);
        let result = interaction
            .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(message))
            .await
            .map(|_| ());
        complete(id, "modal_update_panel", "update_message", result);
        return;
    }
    if !responder::allow_edit_or_followup(
        id,
        InteractionKind::Modal,
        "modal_update_panel",
        "edit_original",
    ) {
        return;
    }
    let edit = panel_edit(panel);
    let result = interaction.edit_response(&ctx.http, edit).await.map(|_| ());
    complete(id, "modal_update_panel", "edit_original", result);
}

pub async fn modal_defer(ctx: &Context, interaction: &ModalInteraction, ephemeral: bool) {
    let id = interaction.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Modal,
        "modal_defer",
        "defer",
        ResponseState::Deferred,
    ) {
        return;
    }
    let msg = CreateInteractionResponseMessage::new().ephemeral(ephemeral);
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Defer(msg))
        .await
        .map(|_| ());
    complete(id, "modal_defer", "defer", result);
}

pub async fn respond_modal(
    ctx: &Context,
    interaction: &ComponentInteraction,
    modal: CreateModal<'static>,
) -> bool {
    let id = interaction.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Component,
        "respond_modal",
        "modal_response",
        ResponseState::Responded,
    ) {
        return false;
    }
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
        .await
        .map(|_| ());
    complete(id, "respond_modal", "modal_response", result)
}

pub async fn modal_reply_panel(
    ctx: &Context,
    interaction: &ModalInteraction,
    panel: Panel,
    ephemeral: bool,
) {
    let id = interaction.id.get();
    if !responder::begin_initial(
        id,
        InteractionKind::Modal,
        "modal_reply_panel",
        "modal_response",
        ResponseState::Responded,
    ) {
        return;
    }
    let message = panel_message(panel, ephemeral);
    let result = interaction
        .create_response(&ctx.http, CreateInteractionResponse::Message(message))
        .await
        .map(|_| ());
    complete(id, "modal_reply_panel", "modal_response", result);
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

fn trim_choice(value: &str) -> String {
    value.chars().take(100).collect()
}

pub async fn respond_autocomplete(
    ctx: &Context,
    command: &CommandInteraction,
    choices: Vec<(String, String)>,
) {
    let id = command.id.get();
    if !responder::begin_autocomplete(id) {
        return;
    }
    let started = responder::start_time(id).unwrap_or_else(Instant::now);
    let choices: Vec<serenity::all::AutocompleteChoice<'static>> = choices
        .into_iter()
        .take(25)
        .map(|(name, value)| {
            serenity::all::AutocompleteChoice::new(trim_choice(&name), trim_choice(&value))
        })
        .collect();
    let response = CreateInteractionResponse::Autocomplete(
        serenity::all::CreateAutocompleteResponse::new().set_choices(choices),
    );
    let result = command
        .create_response(&ctx.http, response)
        .await
        .map(|_| ());
    crate::metrics::metrics()
        .autocomplete
        .record(started.elapsed());
    complete(id, "autocomplete", "autocomplete_response", result);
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

pub fn autocomplete_deadline() -> Duration {
    Duration::from_millis(1800)
}
