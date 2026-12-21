use serde::{Deserialize, Deserializer, Serialize};
use serenity::all::{
    Attachment, AttachmentFlags, ChannelType, Context, GenericGuildChannelRef, GuildChannelRef,
    Message,
};

fn null_or_default<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AttachmentSnapshot {
    #[serde(deserialize_with = "null_or_default")]
    pub attachment_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub file_name: String,
    #[serde(
        default,
        deserialize_with = "null_or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub content_type: String,
    pub size: i64,
    pub width: i32,
    pub height: i32,
    #[serde(deserialize_with = "null_or_default")]
    pub url: String,
    pub spoiler: bool,
    #[serde(
        default,
        deserialize_with = "null_or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub storage_path: String,
    #[serde(
        default,
        deserialize_with = "null_or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub sha256: String,
    #[serde(deserialize_with = "null_or_default")]
    pub status: String,
    #[serde(
        default,
        deserialize_with = "null_or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub error: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MessageSnapshot {
    #[serde(deserialize_with = "null_or_default")]
    pub message_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub guild_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub channel_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub thread_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub author_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub author_name: String,
    #[serde(deserialize_with = "null_or_default")]
    pub author_avatar: String,
    #[serde(deserialize_with = "null_or_default")]
    pub content: String,
    pub created_at: i64,
    pub edited_at: i64,
    pub attachments: Vec<AttachmentSnapshot>,
    #[serde(deserialize_with = "null_or_default")]
    pub embed_json: String,
    #[serde(deserialize_with = "null_or_default")]
    pub sticker_json: String,
    #[serde(deserialize_with = "null_or_default")]
    pub reply_message_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub reply_author: String,
    #[serde(deserialize_with = "null_or_default")]
    pub webhook_id: String,
    #[serde(deserialize_with = "null_or_default")]
    pub message_type: String,
    pub edit_count: i32,
}

#[derive(Clone, Debug)]
pub struct AttachmentUpload {
    pub id: String,
    pub file_name: String,
    pub content_type: String,
    pub size: i64,
    pub width: i32,
    pub height: i32,
    pub url: String,
    pub spoiler: bool,
}

impl AttachmentUpload {
    pub fn from_attachment(attachment: &Attachment) -> Self {
        let file_name = attachment.filename.to_string();
        let spoilered_name = file_name.starts_with("SPOILER_");
        let flagged = attachment
            .flags
            .map(|flags| flags.contains(AttachmentFlags::IS_SPOILER))
            .unwrap_or(false);
        Self {
            id: attachment.id.to_string(),
            file_name,
            content_type: attachment
                .content_type
                .as_ref()
                .map(|value| value.to_string())
                .unwrap_or_default(),
            size: attachment.size as i64,
            width: attachment
                .width
                .map(|value| value.get() as i32)
                .unwrap_or(0),
            height: attachment
                .height
                .map(|value| value.get() as i32)
                .unwrap_or(0),
            url: attachment.url.to_string(),
            spoiler: spoilered_name || flagged,
        }
    }
}

fn effective_name(message: &Message) -> String {
    message
        .member
        .as_ref()
        .and_then(|member| member.nick.as_ref().map(|nick| nick.to_string()))
        .unwrap_or_else(|| message.author.display_name().to_string())
}

fn message_type_name(message: &Message) -> String {
    let name = message.kind.as_str();
    match name {
        "Regular" => "DEFAULT",
        "GroupRecipientAddition" => "RECIPIENT_ADD",
        "GroupRecipientRemoval" => "RECIPIENT_REMOVE",
        "GroupCallCreation" => "CALL",
        "GroupNameUpdate" => "CHANNEL_NAME_CHANGE",
        "GroupIconUpdate" => "CHANNEL_ICON_CHANGE",
        "PinsAdd" => "CHANNEL_PINNED_MESSAGE",
        "MemberJoin" => "USER_JOIN",
        "NitroBoost" => "GUILD_BOOST",
        "NitroTier1" => "GUILD_BOOST_TIER_1",
        "NitroTier2" => "GUILD_BOOST_TIER_2",
        "NitroTier3" => "GUILD_BOOST_TIER_3",
        "ChannelFollowAdd" => "CHANNEL_FOLLOW_ADD",
        "GuildDiscoveryDisqualified" => "GUILD_DISCOVERY_DISQUALIFIED",
        "GuildDiscoveryRequalified" => "GUILD_DISCOVERY_REQUALIFIED",
        "GuildDiscoveryGracePeriodInitialWarning" => "GUILD_DISCOVERY_GRACE_PERIOD_INITIAL_WARNING",
        "GuildDiscoveryGracePeriodFinalWarning" => "GUILD_DISCOVERY_GRACE_PERIOD_FINAL_WARNING",
        "ThreadCreated" => "THREAD_CREATED",
        "InlineReply" => "REPLY",
        "ChatInputCommand" => "CHAT_INPUT_COMMAND",
        "ThreadStarterMessage" => "THREAD_STARTER_MESSAGE",
        "GuildInviteReminder" => "GUILD_INVITE_REMINDER",
        "ContextMenuCommand" => "CONTEXT_MENU_COMMAND",
        "AutoModAction" => "AUTO_MODERATION_ACTION",
        "RoleSubscriptionPurchase" => "ROLE_SUBSCRIPTION_PURCHASE",
        "InteractionPremiumUpsell" => "INTERACTION_PREMIUM_UPSELL",
        "StageStart" => "STAGE_START",
        "StageEnd" => "STAGE_END",
        "StageSpeaker" => "STAGE_SPEAKER",
        "StageTopic" => "STAGE_TOPIC",
        "GuildApplicationPremiumSubscription" => "GUILD_APPLICATION_PREMIUM_SUBSCRIPTION",
        other => return other.to_ascii_uppercase(),
    }
    .to_string()
}

fn attachment_snapshot(attachment: &Attachment) -> AttachmentSnapshot {
    let upload = AttachmentUpload::from_attachment(attachment);
    AttachmentSnapshot {
        attachment_id: upload.id,
        file_name: upload.file_name,
        content_type: upload.content_type,
        size: upload.size,
        width: upload.width,
        height: upload.height,
        url: upload.url,
        spoiler: upload.spoiler,
        storage_path: String::new(),
        sha256: String::new(),
        status: "pending".to_string(),
        error: String::new(),
    }
}

pub fn build_snapshot(ctx: &Context, message: &Message) -> Option<MessageSnapshot> {
    let guild_id = message.guild_id?;
    let mut thread_id = String::new();
    let mut channel_id = message.channel_id.get().to_string();
    let mut resolved_thread = false;
    if let Some(guild) = ctx.cache.guild(guild_id)
        && let Some(channel) = guild.channel(message.channel_id)
    {
        match channel {
            GenericGuildChannelRef::Channel(GuildChannelRef::Viewable(gc)) => {
                channel_id = gc.id.get().to_string();
            }
            GenericGuildChannelRef::Channel(GuildChannelRef::Obfuscated(oc)) => {
                channel_id = oc.id.get().to_string();
            }
            GenericGuildChannelRef::Thread(thread) => {
                resolved_thread = true;
                thread_id = message.channel_id.get().to_string();
                channel_id = thread.parent_id.get().to_string();
            }
        }
    }
    if !resolved_thread
        && message.channel_type.is_some_and(|kind| {
            matches!(
                kind,
                ChannelType::NewsThread | ChannelType::PublicThread | ChannelType::PrivateThread
            )
        })
    {
        thread_id = message.channel_id.get().to_string();
    }

    let attachments = message
        .attachments
        .iter()
        .map(attachment_snapshot)
        .collect::<Vec<_>>();

    let embeds: Vec<_> = message.embeds.iter().collect();
    let embed_json = serde_json::to_string(&embeds).unwrap_or_else(|_| "[]".to_string());
    let stickers: Vec<String> = message
        .sticker_items
        .iter()
        .map(|sticker| sticker.name.to_string())
        .collect();
    let sticker_json = serde_json::to_string(&stickers).unwrap_or_else(|_| "[]".to_string());

    let (reply_message_id, reply_author) = match message.referenced_message.as_deref() {
        Some(reply) => (reply.id.to_string(), effective_name(reply)),
        None => (String::new(), String::new()),
    };
    let webhook_id = if message.webhook_id.is_some() {
        message.author.id.to_string()
    } else {
        String::new()
    };
    let author_avatar = message
        .author
        .avatar_url()
        .unwrap_or_else(|| message.author.default_avatar_url());

    Some(MessageSnapshot {
        message_id: message.id.to_string(),
        guild_id: guild_id.to_string(),
        channel_id,
        thread_id,
        author_id: message.author.id.to_string(),
        author_name: effective_name(message),
        author_avatar,
        content: message.content.to_string(),
        created_at: message.timestamp.unix_timestamp_millis(),
        edited_at: message
            .edited_timestamp
            .map(|timestamp| timestamp.unix_timestamp_millis())
            .unwrap_or(0),
        attachments,
        embed_json,
        sticker_json,
        reply_message_id,
        reply_author,
        webhook_id,
        message_type: message_type_name(message),
        edit_count: 0,
    })
}
