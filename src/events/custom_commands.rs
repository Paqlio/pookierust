use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serenity::all::{
    CommandDataOption, CommandDataOptionValue, CommandOptionType, Context, CreateAllowedMentions,
    CreateCommand, CreateCommandOption, CreateComponent, CreateInteractionResponseMessage,
    FullEvent, GuildId, Interaction, MessageFlags,
};

use crate::core::{BoxFuture, EventRegistration, EventHandler};
use crate::models::{CustomCommand, CustomCommandArgument};
use crate::state::state;
use crate::ui::{Panel, trim};
use crate::utils::interaction::respond_autocomplete;

const TYPES: [&str; 6] = ["STRING", "INTEGER", "BOOLEAN", "USER", "CHANNEL", "ROLE"];
const MAX_ARGUMENTS: usize = 10;
const MAX_CHOICES: usize = 25;

fn cooldowns() -> &'static Mutex<HashMap<String, i64>> {
    static COOLDOWNS: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    COOLDOWNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn trim_chars(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        value.chars().take(max).collect()
    }
}

pub fn defined_names(commands: &[CustomCommand]) -> Vec<String> {
    commands.iter().map(|command| command.name.clone()).collect()
}

pub fn list_commands(guild_id: Option<&str>) -> Vec<CustomCommand> {
    state().custom_commands.read(|data| {
        data.commands
            .iter()
            .filter(|command| guild_id.is_none_or(|guild| command.guild_id.as_str() == guild))
            .cloned()
            .collect()
    })
}

pub fn find_command(guild_id: Option<&str>, id: &str) -> Option<CustomCommand> {
    state().custom_commands.read(|data| {
        data.commands
            .iter()
            .find(|command| {
                command.id.as_str() == id && guild_id.is_none_or(|guild| command.guild_id.as_str() == guild)
            })
            .cloned()
    })
}

fn valid_name(value: &str) -> bool {
    let len = value.len();
    (1..=32).contains(&len)
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn collides_with_builtin(name: &str) -> bool {
    let lower = name.to_lowercase();
    crate::command_manager()
        .names()
        .iter()
        .any(|builtin| builtin.eq_ignore_ascii_case(&lower))
}

pub fn validate_command(command: &mut CustomCommand) -> Result<(), String> {
    if command.guild_id.trim().is_empty() {
        return Err("Brak guildId.".into());
    }
    if !valid_name(&command.name) {
        return Err("Nazwa komendy musi miec 1-32 znaki: a-z, 0-9, _ lub -.".into());
    }
    if collides_with_builtin(&command.name) {
        return Err("Nazwa koliduje z istniejaca komenda.".into());
    }
    if command.arguments.len() > MAX_ARGUMENTS {
        command.arguments.truncate(MAX_ARGUMENTS);
    }
    let mut names = std::collections::HashSet::new();
    for argument in &mut command.arguments {
        if !valid_name(&argument.name) {
            return Err("Nazwa argumentu musi miec 1-32 znaki: a-z, 0-9, _ lub -.".into());
        }
        if !names.insert(argument.name.clone()) {
            return Err(format!(
                "Argument '{}' wystepuje wielokrotnie.",
                argument.name
            ));
        }
        let type_value = argument.kind.to_uppercase();
        argument.kind = if TYPES.contains(&type_value.as_str()) {
            type_value
        } else {
            "STRING".into()
        };
        if argument.description.chars().count() > 100 {
            argument.description = argument.description.chars().take(100).collect();
        }
        if argument.choices.len() > MAX_CHOICES {
            argument.choices.truncate(MAX_CHOICES);
        }
        let cleaned: Vec<String> = argument
            .choices
            .iter()
            .map(|choice| trim_chars(choice, 100))
            .filter(|choice| !choice.trim().is_empty())
            .collect();
        argument.choices = cleaned;
    }
    command.cooldown_seconds = command.cooldown_seconds.clamp(1, 86400);
    if command.response.chars().count() > 4000 {
        command.response = command.response.chars().take(4000).collect();
    }
    if command.description.chars().count() > 100 {
        command.description = command.description.chars().take(100).collect();
    }
    Ok(())
}

pub fn save_command(command: CustomCommand) -> Result<CustomCommand, String> {
    let mut command = command;
    validate_command(&mut command)?;
    if command.id.trim().is_empty() {
        command.id = uuid::Uuid::new_v4().to_string();
    }
    command.updated_at = now_epoch();
    let saved = command.clone();
    state().custom_commands.write(|data| {
        if let Some(existing) = data
            .commands
            .iter_mut()
            .find(|item| item.id == command.id && item.guild_id == command.guild_id)
        {
            existing.name = command.name.clone();
            existing.description = command.description.clone();
            existing.response = command.response.clone();
            existing.ephemeral = command.ephemeral;
            existing.enabled = command.enabled;
            existing.use_components = command.use_components;
            existing.required_role = command.required_role.clone();
            existing.allowed_channel = command.allowed_channel.clone();
            existing.cooldown_seconds = command.cooldown_seconds;
            existing.arguments = command.arguments.clone();
            existing.updated_at = command.updated_at;
        } else {
            data.commands.push(command.clone());
        }
    });
    state().custom_commands.save();
    Ok(saved)
}

pub fn delete_command(guild_id: &str, id: &str) -> bool {
    let removed = state().custom_commands.write(|data| {
        let before = data.commands.len();
        data.commands
            .retain(|command| !(command.id.as_str() == id && command.guild_id.as_str() == guild_id));
        data.commands.len() != before
    });
    if removed {
        state().custom_commands.save();
    }
    removed
}

fn effective_arguments(command: &CustomCommand) -> Vec<CustomCommandArgument> {
    if !command.arguments.is_empty() {
        return command.arguments.clone();
    }
    vec![CustomCommandArgument {
        name: "argument".into(),
        description: "Opcjonalny argument".into(),
        kind: "STRING".into(),
        required: false,
        choices: Vec::new(),
    }]
}

fn option_type(value: &str) -> CommandOptionType {
    match value.to_uppercase().as_str() {
        "INTEGER" => CommandOptionType::Integer,
        "BOOLEAN" => CommandOptionType::Boolean,
        "USER" => CommandOptionType::User,
        "CHANNEL" => CommandOptionType::Channel,
        "ROLE" => CommandOptionType::Role,
        _ => CommandOptionType::String,
    }
}

fn command_option(argument: &CustomCommandArgument) -> CreateCommandOption<'static> {
    let kind = option_type(&argument.kind);
    let description = if argument.description.trim().is_empty() {
        "Parametr".to_string()
    } else {
        argument.description.clone()
    };
    let mut option =
        CreateCommandOption::new(kind, argument.name.clone(), description).required(argument.required);
    if !argument.choices.is_empty()
        && matches!(kind, CommandOptionType::String | CommandOptionType::Integer)
    {
        let mut count = 0usize;
        for choice in &argument.choices {
            if count >= MAX_CHOICES {
                break;
            }
            if choice.trim().is_empty() {
                continue;
            }
            if kind == CommandOptionType::Integer {
                if let Ok(value) = choice.trim().parse::<i64>() {
                    option = option.add_int_choice(trim_chars(choice, 100), value);
                    count += 1;
                }
            } else {
                let name = trim_chars(choice, 100);
                option = option.add_string_choice(name.clone(), name);
                count += 1;
            }
        }
    }
    option
}

pub fn build_guild_commands(guild_id: &str) -> Vec<CreateCommand<'static>> {
    let commands = list_commands(Some(guild_id));
    let mut result = Vec::new();
    for command in commands {
        if !command.enabled {
            continue;
        }
        if crate::command_manager().command(command.name.as_str()).is_some() {
            tracing::warn!(
                "[CustomCommands] Nazwa '{}' koliduje z wbudowana komenda - pomijam.",
                command.name
            );
            continue;
        }
        let description = if command.description.trim().is_empty() {
            "Custom command".to_string()
        } else {
            command.description.clone()
        };
        let mut builder = CreateCommand::new(command.name.clone()).description(description);
        for argument in effective_arguments(&command) {
            builder = builder.add_option(command_option(&argument));
        }
        result.push(builder);
        if result.len() >= 100 {
            break;
        }
    }
    result
}

pub async fn sync_guild_commands(ctx: &Context, guild_id: GuildId) -> usize {
    let guild_key = guild_id.to_string();
    let custom = build_guild_commands(&guild_key);
    let count = custom.len();
    let mut commands = crate::command_manager().definitions();
    commands.extend(custom);
    commands.truncate(100);
    let name = ctx
        .cache
        .guild(guild_id)
        .map(|guild| guild.name.to_string())
        .unwrap_or_else(|| guild_key.clone());
    match guild_id.set_commands(&ctx.http, &commands).await {
        Ok(_) => tracing::info!(
            "[CustomCommands] Zsynchronizowano {} komend ({count} custom) na {name}",
            commands.len()
        ),
        Err(error) => tracing::error!("[CustomCommands] Synchronizacja: {error}"),
    }
    count
}

pub async fn sync_guild_id_string(ctx: &Context, guild_id: &str) -> usize {
    let Some(guild_id) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return 0;
    };
    sync_guild_commands(ctx, guild_id).await
}

pub async fn sync_all_guild_commands(ctx: &Context) {
    for guild_id in ctx.cache.guilds() {
        sync_guild_commands(ctx, guild_id).await;
    }
}

fn argument_value(option: &CommandDataOption) -> String {
    match &option.value {
        CommandDataOptionValue::User(id) => format!("<@{id}>"),
        CommandDataOptionValue::Channel(id) => format!("<#{id}>"),
        CommandDataOptionValue::Role(id) => format!("<@&{id}>"),
        CommandDataOptionValue::Boolean(value) => value.to_string(),
        CommandDataOptionValue::Integer(value) => value.to_string(),
        CommandDataOptionValue::Number(value) => value.to_string(),
        CommandDataOptionValue::String(value) => value.to_string(),
        CommandDataOptionValue::Mentionable(id) => format!("<@{id}>"),
        other => format!("{other:?}"),
    }
}

async fn handle_slash(ctx: &Context, command: &serenity::all::CommandInteraction) {
    let Some(guild_id) = command.guild_id else {
        return;
    };
    if crate::command_manager().command(command.data.name.as_str()).is_some() {
        // Wbudowana komenda jest obslugiwana przez CommandManager; custom command
        // o tej samej nazwie jest ignorowany, aby nie odpowiedziec dwa razy.
        return;
    }
    crate::utils::responder::set_handler(format!("custom_command:{}", command.data.name));
    let guild_key = guild_id.to_string();
    let Some(custom) = state().custom_commands.read(|data| {
        data.commands
            .iter()
            .find(|item| item.enabled && item.guild_id.as_str() == guild_key.as_str() && item.name.as_str() == command.data.name.as_str())
            .cloned()
    }) else {
        return;
    };

    if !custom.allowed_channel.trim().is_empty()
        && custom.allowed_channel != command.channel_id.to_string()
    {
        let msg = CreateInteractionResponseMessage::new()
            .content("Ta komenda nie jest dostępna na tym kanale.")
            .ephemeral(true)
            .allowed_mentions(CreateAllowedMentions::new());
        crate::utils::interaction::reply_raw(ctx, command, msg, "custom_command").await;
        return;
    }

    if !custom.required_role.trim().is_empty() {
        let guild = ctx.cache.guild(guild_id).as_deref().cloned();
        let member = command.member.as_ref();
        let role_ok = match crate::utils::helpers::parse_role_id(&custom.required_role) {
            Some(role_id) => {
                let exists = guild
                    .as_ref()
                    .is_none_or(|guild| guild.roles.contains_key(&role_id));
                let has_role = member.is_some_and(|member| member.roles.contains(&role_id));
                exists && has_role
            }
            None => false,
        };
        if !role_ok {
            let msg = CreateInteractionResponseMessage::new()
                .content("Brak wymaganej roli do użycia tej komendy.")
                .ephemeral(true)
                .allowed_mentions(CreateAllowedMentions::new());
            crate::utils::interaction::reply_raw(ctx, command, msg, "custom_command").await;
            return;
        }
    }

    let key = format!("{}:{}", custom.id, command.user.id);
    let now = now_millis();
    let allowed = {
        let mut map = cooldowns().lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, time| now - *time <= 3_600_000);
        }
        let last = map.get(&key).copied().unwrap_or(0);
        if now - last < (custom.cooldown_seconds.max(1) as i64) * 1000 {
            false
        } else {
            map.insert(key, now);
            true
        }
    };
    if !allowed {
        let msg = CreateInteractionResponseMessage::new()
            .content("Odczekaj chwilę przed ponownym użyciem.")
            .ephemeral(true)
            .allowed_mentions(CreateAllowedMentions::new());
        crate::utils::interaction::reply_raw(ctx, command, msg, "custom_command").await;
        return;
    }

    let (guild_name, guild_members) = ctx
        .cache
        .guild(guild_id)
        .map(|guild| {
            (
                guild.name.to_string(),
                guild.member_count.get().to_string(),
            )
        })
        .unwrap_or_default();
    let user_name = command
        .member
        .as_ref()
        .map(|member| member.display_name().to_string())
        .unwrap_or_else(|| command.user.display_name().to_string());
    let user_avatar = command
        .user
        .avatar_url()
        .unwrap_or_else(|| command.user.default_avatar_url());
    let channel_name = command
        .channel
        .base()
        .name
        .as_deref()
        .unwrap_or_default()
        .to_string();

    let mut variables: HashMap<String, String> = HashMap::new();
    variables.insert("user.id".into(), command.user.id.to_string());
    variables.insert("user.name".into(), user_name);
    variables.insert("user.mention".into(), format!("<@{}>", command.user.id));
    variables.insert("user.avatar".into(), user_avatar);
    variables.insert("guild.name".into(), guild_name);
    variables.insert("guild.memberCount".into(), guild_members);
    variables.insert("channel.name".into(), channel_name);
    variables.insert(
        "channel.mention".into(),
        format!("<#{}>", command.channel_id),
    );
    variables.insert("channel.id".into(), command.channel_id.to_string());
    for option in command.data.options.iter() {
        variables.insert(
            format!("argument.{}", option.name),
            argument_value(option),
        );
    }
    variables
        .entry("argument.name".to_string())
        .or_default();

    let mut text = crate::utils::helpers::admin_render(&custom.response, &variables);
    if text.trim().is_empty() {
        text = "Komenda nie ma jeszcze treści.".to_string();
    }

    if custom.use_components {
        let panel = Panel::new("", 0xEE266F)
            .text(trim(&text, 3900))
            .small(&custom.name);
        let container = panel.into_container();
        let message = CreateInteractionResponseMessage::new()
            .flags(MessageFlags::IS_COMPONENTS_V2)
            .components(vec![CreateComponent::Container(container)])
            .ephemeral(custom.ephemeral)
            .allowed_mentions(CreateAllowedMentions::new());
        crate::utils::interaction::reply_raw(ctx, command, message, "custom_command").await;
    } else {
        let message = CreateInteractionResponseMessage::new()
            .content(trim(&text, 1990))
            .ephemeral(custom.ephemeral)
            .allowed_mentions(CreateAllowedMentions::new());
        crate::utils::interaction::reply_raw(ctx, command, message, "custom_command").await;
    }

    let mut data = HashMap::new();
    data.insert("command".to_string(), custom.name.clone());
    data.insert("channel.id".to_string(), command.channel_id.to_string());
    for option in command.data.options.iter() {
        data.insert(format!("argument.{}", option.name), argument_value(option));
    }
    crate::events::workflows::trigger_event(
        "CUSTOM_COMMAND",
        &guild_id.to_string(),
        &command.user.id.to_string(),
        None,
        data,
    );
}

async fn handle_autocomplete(ctx: &Context, command: &serenity::all::CommandInteraction) {
    let Some(guild_id) = command.guild_id else {
        return;
    };
    if crate::command_manager().command(command.data.name.as_str()).is_some() {
        // Autocomplete wbudowanej komendy nalezy wylacznie do CommandManager.
        return;
    }
    let guild_key = guild_id.to_string();
    let Some(custom) = state().custom_commands.read(|data| {
        data.commands
            .iter()
            .find(|item| item.enabled && item.guild_id.as_str() == guild_key.as_str() && item.name.as_str() == command.data.name.as_str())
            .cloned()
    }) else {
        // Nie odpowiadamy tutaj - centralny dispatcher wysle pusta liste,
        // jesli zaden handler nie obsluzyl autocomplete.
        return;
    };
    crate::utils::responder::set_handler(format!("custom_autocomplete:{}", command.data.name));
    let Some(focused) = command.data.autocomplete() else {
        respond_autocomplete(ctx, command, Vec::new()).await;
        return;
    };
    let focused_name = focused.name.to_string();
    let query = focused.value.to_string().to_lowercase();
    let Some(argument) = effective_arguments(&custom)
        .into_iter()
        .find(|item| item.name.as_str() == focused_name.as_str())
    else {
        respond_autocomplete(ctx, command, Vec::new()).await;
        return;
    };
    if argument.choices.is_empty() {
        respond_autocomplete(ctx, command, Vec::new()).await;
        return;
    }
    let mut choices = Vec::new();
    for choice in argument.choices {
        if choice.trim().is_empty() {
            continue;
        }
        if !query.trim().is_empty() && !choice.to_lowercase().contains(&query) {
            continue;
        }
        choices.push((trim(&choice, 100), choice.clone()));
        if choices.len() >= MAX_CHOICES {
            break;
        }
    }
    respond_autocomplete(ctx, command, choices).await;
}

pub struct CustomCommandHandler;

impl EventHandler for CustomCommandHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[InteractionCreate]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let FullEvent::InteractionCreate { interaction, .. } = event {
                match interaction {
                    Interaction::Command(command) => handle_slash(ctx, command).await,
                    Interaction::Autocomplete(command) => handle_autocomplete(ctx, command).await,
                    _ => {}
                }
            }
        })
    }
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(CustomCommandHandler) as Box<dyn EventHandler>,
    }
}
