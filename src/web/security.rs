use serde_json::{json, Value};
use serenity::all::{Guild, GuildChannelRef, GenericChannelId, GenericGuildChannelRef, Member, Permissions, Role};

use crate::config::Settings;

pub const DASHBOARD_VIEW: &str = "dashboard.view";
pub const ANALYTICS_VIEW: &str = "analytics.view";
pub const WRAPPED_VIEW: &str = "wrapped.view";
pub const WRAPPED_PUBLISH: &str = "wrapped.publish";
pub const USERS_VIEW: &str = "users.view";
pub const USERS_MANAGE: &str = "users.manage";
pub const LEVELING_VIEW: &str = "leveling.view";
pub const LEVELING_MANAGE: &str = "leveling.manage";
pub const MODERATION_VIEW: &str = "moderation.view";
pub const MODERATION_MANAGE: &str = "moderation.manage";
pub const TICKETS_VIEW: &str = "tickets.view";
pub const TICKETS_MANAGE: &str = "tickets.manage";
pub const MESSAGES_CREATE: &str = "messages.create";
pub const MESSAGES_PUBLISH: &str = "messages.publish";
pub const GIVEAWAYS_MANAGE: &str = "giveaways.manage";
pub const POLLS_MANAGE: &str = "polls.manage";
pub const SUGGESTIONS_MANAGE: &str = "suggestions.manage";
pub const ROLES_MANAGE: &str = "roles.manage";
pub const CONFIG_VIEW: &str = "config.view";
pub const CONFIG_MANAGE: &str = "config.manage";
pub const SYSTEM_VIEW: &str = "system.view";
pub const SYSTEM_MANAGE: &str = "system.manage";
pub const AUDIT_VIEW: &str = "audit.view";
pub const PERMISSIONS_VIEW: &str = "permissions.view";
pub const PERMISSIONS_MANAGE: &str = "permissions.manage";
pub const BACKUPS_VIEW: &str = "backups.view";
pub const BACKUPS_CREATE: &str = "backups.create";
pub const BACKUPS_RESTORE: &str = "backups.restore";
pub const DIAGNOSTICS_VIEW: &str = "diagnostics.view";
pub const DIAGNOSTICS_MANAGE: &str = "diagnostics.manage";
pub const WORKFLOWS_VIEW: &str = "workflows.view";
pub const WORKFLOWS_MANAGE: &str = "workflows.manage";
pub const COMMANDS_MANAGE: &str = "commands.manage";
pub const COMPONENTS_MANAGE: &str = "components.manage";
pub const COMPONENTS_PUBLISH: &str = "components.publish";
pub const NOTIFICATIONS_VIEW: &str = "notifications.view";
pub const NOTIFICATIONS_MANAGE: &str = "notifications.manage";

const ALL: &[&str] = &[
    DASHBOARD_VIEW,
    ANALYTICS_VIEW,
    WRAPPED_VIEW,
    WRAPPED_PUBLISH,
    USERS_VIEW,
    USERS_MANAGE,
    LEVELING_VIEW,
    LEVELING_MANAGE,
    MODERATION_VIEW,
    MODERATION_MANAGE,
    TICKETS_VIEW,
    TICKETS_MANAGE,
    MESSAGES_CREATE,
    MESSAGES_PUBLISH,
    GIVEAWAYS_MANAGE,
    POLLS_MANAGE,
    SUGGESTIONS_MANAGE,
    ROLES_MANAGE,
    CONFIG_VIEW,
    CONFIG_MANAGE,
    SYSTEM_VIEW,
    SYSTEM_MANAGE,
    AUDIT_VIEW,
    PERMISSIONS_VIEW,
    PERMISSIONS_MANAGE,
    BACKUPS_VIEW,
    BACKUPS_CREATE,
    BACKUPS_RESTORE,
    DIAGNOSTICS_VIEW,
    DIAGNOSTICS_MANAGE,
    WORKFLOWS_VIEW,
    WORKFLOWS_MANAGE,
    COMMANDS_MANAGE,
    COMPONENTS_MANAGE,
    COMPONENTS_PUBLISH,
    NOTIFICATIONS_VIEW,
    NOTIFICATIONS_MANAGE,
];

const MODERATOR: &[&str] = &[
    DASHBOARD_VIEW,
    ANALYTICS_VIEW,
    WRAPPED_VIEW,
    USERS_VIEW,
    USERS_MANAGE,
    LEVELING_VIEW,
    MODERATION_VIEW,
    MODERATION_MANAGE,
    TICKETS_VIEW,
    TICKETS_MANAGE,
    MESSAGES_CREATE,
    GIVEAWAYS_MANAGE,
    POLLS_MANAGE,
    SUGGESTIONS_MANAGE,
    AUDIT_VIEW,
    PERMISSIONS_VIEW,
    DIAGNOSTICS_VIEW,
    BACKUPS_VIEW,
    NOTIFICATIONS_VIEW,
    WORKFLOWS_VIEW,
];

const HELPER: &[&str] = &[
    DASHBOARD_VIEW,
    ANALYTICS_VIEW,
    WRAPPED_VIEW,
    USERS_VIEW,
    LEVELING_VIEW,
    MODERATION_VIEW,
    TICKETS_VIEW,
    MESSAGES_CREATE,
    SUGGESTIONS_MANAGE,
];

const VIEWER: &[&str] = &[DASHBOARD_VIEW, ANALYTICS_VIEW, WRAPPED_VIEW, LEVELING_VIEW];

pub fn permissions_for(guild: &Guild, member: &Member, settings: &Settings) -> Vec<&'static str> {
    if member.user.id == guild.owner_id {
        return ALL.to_vec();
    }
    let perms = guild.member_permissions(member);
    if perms.contains(Permissions::ADMINISTRATOR) {
        return ALL.to_vec();
    }
    if perms.contains(Permissions::MODERATE_MEMBERS)
        || perms.contains(Permissions::KICK_MEMBERS)
        || perms.contains(Permissions::BAN_MEMBERS)
        || perms.contains(Permissions::MANAGE_CHANNELS)
    {
        return MODERATOR.to_vec();
    }
    let has_role = |id: &str| {
        !id.trim().is_empty()
            && member
                .roles
                .iter()
                .any(|role| role.get().to_string() == id.trim())
    };
    if has_role(&settings.support_role) {
        return HELPER.to_vec();
    }
    if has_role(&settings.verify_role) {
        return VIEWER.to_vec();
    }
    VIEWER.to_vec()
}

pub fn permissions(guild: &Guild, member: Option<&Member>, settings: &Settings) -> Vec<&'static str> {
    let Some(member) = member else {
        return Vec::new();
    };
    permissions_for(guild, member, settings)
}

pub fn has_in(
    guild: &Guild,
    member: &Member,
    settings: &Settings,
    permission: &str,
) -> bool {
    permissions_for(guild, member, settings).contains(&permission)
}

pub fn level_for(guild: &Guild, member: Option<&Member>, settings: &Settings) -> &'static str {
    let Some(member) = member else {
        return "none";
    };
    if member.user.id == guild.owner_id {
        return "owner";
    }
    let perms = guild.member_permissions(member);
    if perms.contains(Permissions::ADMINISTRATOR) {
        return "administrator";
    }
    let granted = permissions_for(guild, member, settings);
    if granted.as_slice() == MODERATOR {
        return "moderator";
    }
    if granted.as_slice() == HELPER {
        return "helper";
    }
    "viewer"
}

pub fn can_manage_role(guild: &Guild, actor: &Member, role: &Role) -> bool {
    if role.id.get() == guild.id.get() || role.managed() {
        return false;
    }
    if actor.user.id == guild.owner_id {
        return true;
    }
    let perms = guild.member_permissions(actor);
    if perms.contains(Permissions::ADMINISTRATOR) {
        return true;
    }
    let highest = actor
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .map(|role| role.position)
        .max()
        .unwrap_or(0);
    role.position < highest
}

pub fn can_assign_role(guild: &Guild, actor: &Member, role: &Role) -> bool {
    if actor.user.id == guild.owner_id
        || guild.member_permissions(actor).contains(Permissions::ADMINISTRATOR)
    {
        return true;
    }
    let highest = actor
        .roles
        .iter()
        .filter_map(|role_id| guild.roles.get(role_id))
        .map(|role| role.position)
        .max()
        .unwrap_or(0);
    role.position < highest
}

pub fn can_manage_member(guild: &Guild, actor: &Member, target: &Member) -> bool {
    if target.user.id == guild.owner_id {
        return false;
    }
    let actor_perms = guild.member_permissions(actor);
    if target.user.id == actor.user.id && !actor_perms.contains(Permissions::ADMINISTRATOR) {
        return false;
    }
    let highest = |member: &Member| {
        member
            .roles
            .iter()
            .filter_map(|role_id| guild.roles.get(role_id))
            .map(|role| role.position)
            .max()
            .unwrap_or(0)
    };
    if actor.user.id == guild.owner_id {
        return true;
    }
    if actor_perms.contains(Permissions::ADMINISTRATOR) {
        return highest(target) < highest(actor) || target.user.id == actor.user.id;
    }
    highest(actor) > highest(target)
}

pub fn permission_pairs() -> &'static [(&'static str, Permissions)] {
    &[
        ("CREATE_INSTANT_INVITE", Permissions::CREATE_INSTANT_INVITE),
        ("KICK_MEMBERS", Permissions::KICK_MEMBERS),
        ("BAN_MEMBERS", Permissions::BAN_MEMBERS),
        ("ADMINISTRATOR", Permissions::ADMINISTRATOR),
        ("MANAGE_CHANNELS", Permissions::MANAGE_CHANNELS),
        ("MANAGE_GUILD", Permissions::MANAGE_GUILD),
        ("ADD_REACTIONS", Permissions::ADD_REACTIONS),
        ("VIEW_AUDIT_LOG", Permissions::VIEW_AUDIT_LOG),
        ("PRIORITY_SPEAKER", Permissions::PRIORITY_SPEAKER),
        ("STREAM", Permissions::STREAM),
        ("VIEW_CHANNEL", Permissions::VIEW_CHANNEL),
        ("SEND_MESSAGES", Permissions::SEND_MESSAGES),
        ("SEND_TTS_MESSAGES", Permissions::SEND_TTS_MESSAGES),
        ("MANAGE_MESSAGES", Permissions::MANAGE_MESSAGES),
        ("EMBED_LINKS", Permissions::EMBED_LINKS),
        ("ATTACH_FILES", Permissions::ATTACH_FILES),
        ("READ_MESSAGE_HISTORY", Permissions::READ_MESSAGE_HISTORY),
        ("MENTION_EVERYONE", Permissions::MENTION_EVERYONE),
        ("USE_EXTERNAL_EMOJIS", Permissions::USE_EXTERNAL_EMOJIS),
        ("VIEW_GUILD_INSIGHTS", Permissions::VIEW_GUILD_INSIGHTS),
        ("CONNECT", Permissions::CONNECT),
        ("SPEAK", Permissions::SPEAK),
        ("MUTE_MEMBERS", Permissions::MUTE_MEMBERS),
        ("DEAFEN_MEMBERS", Permissions::DEAFEN_MEMBERS),
        ("MOVE_MEMBERS", Permissions::MOVE_MEMBERS),
        ("USE_VAD", Permissions::USE_VAD),
        ("CHANGE_NICKNAME", Permissions::CHANGE_NICKNAME),
        ("MANAGE_NICKNAMES", Permissions::MANAGE_NICKNAMES),
        ("MANAGE_ROLES", Permissions::MANAGE_ROLES),
        ("MANAGE_WEBHOOKS", Permissions::MANAGE_WEBHOOKS),
        (
            "MANAGE_GUILD_EXPRESSIONS",
            Permissions::MANAGE_GUILD_EXPRESSIONS,
        ),
        (
            "USE_APPLICATION_COMMANDS",
            Permissions::USE_APPLICATION_COMMANDS,
        ),
        ("REQUEST_TO_SPEAK", Permissions::REQUEST_TO_SPEAK),
        ("MANAGE_EVENTS", Permissions::MANAGE_EVENTS),
        ("MANAGE_THREADS", Permissions::MANAGE_THREADS),
        (
            "CREATE_PUBLIC_THREADS",
            Permissions::CREATE_PUBLIC_THREADS,
        ),
        (
            "CREATE_PRIVATE_THREADS",
            Permissions::CREATE_PRIVATE_THREADS,
        ),
        (
            "USE_EXTERNAL_STICKERS",
            Permissions::USE_EXTERNAL_STICKERS,
        ),
        (
            "SEND_MESSAGES_IN_THREADS",
            Permissions::SEND_MESSAGES_IN_THREADS,
        ),
        (
            "USE_EMBEDDED_ACTIVITIES",
            Permissions::USE_EMBEDDED_ACTIVITIES,
        ),
        ("MODERATE_MEMBERS", Permissions::MODERATE_MEMBERS),
        ("USE_SOUNDBOARD", Permissions::USE_SOUNDBOARD),
        (
            "CREATE_GUILD_EXPRESSIONS",
            Permissions::CREATE_GUILD_EXPRESSIONS,
        ),
        ("CREATE_EVENTS", Permissions::CREATE_EVENTS),
        ("USE_EXTERNAL_SOUNDS", Permissions::USE_EXTERNAL_SOUNDS),
        (
            "SEND_VOICE_MESSAGES",
            Permissions::SEND_VOICE_MESSAGES,
        ),
        (
            "SET_VOICE_CHANNEL_STATUS",
            Permissions::SET_VOICE_CHANNEL_STATUS,
        ),
        ("SEND_POLLS", Permissions::SEND_POLLS),
        ("USE_EXTERNAL_APPS", Permissions::USE_EXTERNAL_APPS),
        ("PIN_MESSAGES", Permissions::PIN_MESSAGES),
        ("BYPASS_SLOWMODE", Permissions::BYPASS_SLOWMODE),
    ]
}

pub fn permission_by_name(name: &str) -> Option<Permissions> {
    let upper = name.trim().to_uppercase();
    permission_pairs()
        .iter()
        .find(|(key, _)| *key == upper.as_str())
        .map(|(_, permission)| *permission)
}

pub fn permission_names(perms: Permissions) -> Vec<&'static str> {
    permission_pairs()
        .iter()
        .filter(|(_, permission)| perms.contains(*permission))
        .map(|(name, _)| *name)
        .collect()
}

pub fn permission_mask(
    guild: &Guild,
    actor: &Member,
    body: &Value,
) -> Permissions {
    let Some(element) = body.get("permissions") else {
        return Permissions::empty();
    };
    if let Some(raw) = element.as_u64() {
        return Permissions::from_bits_truncate(raw);
    }
    if let Some(raw) = element.as_i64() {
        return Permissions::from_bits_truncate(raw.max(0) as u64);
    }
    let Some(items) = element.as_array() else {
        return Permissions::empty();
    };
    let actor_perms = guild.member_permissions(actor);
    let is_owner_or_admin = actor.user.id == guild.owner_id
        || actor_perms.contains(Permissions::ADMINISTRATOR);
    let mut result = Permissions::empty();
    for item in items {
        let Some(name) = item.as_str() else {
            continue;
        };
        let Some(permission) = permission_by_name(name) else {
            continue;
        };
        if !is_owner_or_admin && !actor_perms.contains(permission) {
            continue;
        }
        result |= permission;
    }
    result
}

pub fn role_json(guild: &Guild, role: &Role) -> Value {
    let names: Vec<String> = permission_names(role.permissions)
        .into_iter()
        .map(str::to_string)
        .collect();
    json!({
        "id": role.id.get().to_string(),
        "name": role.name.to_string(),
        "color": role.colour.0,
        "position": role.position,
        "managed": role.managed(),
        "publicRole": role.id.get() == guild.id.get(),
        "hoisted": role.hoist(),
        "mentionable": role.mentionable(),
        "permissions": role.permissions.bits() as i64,
        "permissionNames": names,
    })
}

pub fn effective_permissions(
    guild: &Guild,
    member: &Member,
    channel_id: serenity::all::ChannelId,
) -> Vec<Value> {
    let channel = guild.channel(GenericChannelId::new(channel_id.get()));
    let effective = match channel {
        Some(GenericGuildChannelRef::Channel(GuildChannelRef::Viewable(viewable))) => {
            guild.user_permissions_in(viewable, member)
        }
        _ => guild.member_permissions(member),
    };
    permission_pairs()
        .iter()
        .map(|(name, permission)| {
            json!({
                "permission": name,
                "allowed": effective.contains(*permission),
                "reasons": [],
                "source": "discord",
            })
        })
        .collect()
}

pub fn inspect_risks(guild: &Guild) -> Vec<Value> {
    let mut risks = Vec::new();
    let mut admin_roles: Vec<&Role> = guild
        .roles
        .iter()
        .filter(|role| {
            role.id.get() != guild.id.get()
                && !role.managed()
                && role.permissions.contains(Permissions::ADMINISTRATOR)
        })
        .collect();
    admin_roles.sort_by_key(|a| std::cmp::Reverse(a.position));
    for role in admin_roles {
        risks.push(json!({
            "severity": "HIGH",
            "code": "role.administrator",
            "title": "Rola z uprawnieniem Administrator",
            "description": format!("Rola {} posiada pełne uprawnienia administratora.", role.name),
            "resourceId": role.id.get().to_string(),
            "resourceName": role.name.to_string(),
            "impact": "Każdy członek z tą rolą może zmienić konfigurację serwera i bota.",
            "fix": "Usuń uprawnienie Administrator i nadaj wyłącznie potrzebne uprawnienia.",
        }));
    }
    for role in guild.roles.iter() {
        let everyone = role.id.get() == guild.id.get();
        if role.permissions.contains(Permissions::ADMINISTRATOR) && everyone {
            risks.push(json!({
                "severity": "CRITICAL",
                "code": "role.everyone_admin",
                "title": "Rola @everyone ma uprawnienie Administrator",
                "description": "Wszyscy członkowie serwera mają pełne uprawnienia.",
                "resourceId": role.id.get().to_string(),
                "resourceName": role.name.to_string(),
                "impact": "Każdy może zmodyfikować serwer.",
                "fix": "Natychmiast usuń uprawnienie Administrator z roli @everyone.",
            }));
            continue;
        }
        for (name, permission) in permission_pairs() {
            if *name != "ADMINISTRATOR"
                && *name != "MANAGE_ROLES"
                && *name != "MANAGE_CHANNELS"
                && *name != "BAN_MEMBERS"
            {
                continue;
            }
            if role.permissions.contains(*permission) && everyone && !role.managed() {
                risks.push(json!({
                    "severity": "MEDIUM",
                    "code": format!("role.everyone_{}", name.to_lowercase()),
                    "title": format!("Rola @everyone posiada uprawnienie {name}"),
                    "description": "Uprawnienie jest przyznane wszystkim członkom.",
                    "resourceId": role.id.get().to_string(),
                    "resourceName": role.name.to_string(),
                    "impact": "Uprawnienie może być nadużywane przez niezweryfikowanych użytkowników.",
                    "fix": "Odbierz uprawnienie roli @everyone i nadaj je wybranej roli.",
                }));
            }
        }
    }
    risks
}
