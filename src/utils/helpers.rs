use std::collections::HashMap;

use chrono::Local;
use serenity::all::{Guild, GuildId, Member, RoleId, UserId};

/// Java `AdminVariables.render`: replace `{key}` placeholders and then `{date}` / `{time}`.
pub fn admin_render(template: &str, variables: &HashMap<String, String>) -> String {
    if template.is_empty() {
        return String::new();
    }
    let mut result = template.to_string();
    for (key, value) in variables {
        let placeholder = format!("{{{key}}}");
        if result.contains(&placeholder) {
            result = result.replace(&placeholder, value);
        }
    }
    let now = Local::now();
    result = result.replace("{date}", &now.format("%d.%m.%Y").to_string());
    result = result.replace("{time}", &now.format("%H:%M").to_string());
    result
}

pub fn first_non_blank(values: &[&str]) -> String {
    for value in values {
        if !value.trim().is_empty() {
            return (*value).to_string();
        }
    }
    String::new()
}

pub fn parse_u64(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok()
}

pub fn parse_channel_id(value: &str) -> Option<serenity::all::GenericChannelId> {
    parse_u64(value).map(serenity::all::GenericChannelId::new)
}

pub fn parse_guild_id(value: &str) -> Option<GuildId> {
    parse_u64(value).map(GuildId::new)
}

pub fn parse_role_id(value: &str) -> Option<RoleId> {
    parse_u64(value).map(RoleId::new)
}

pub fn parse_user_id(value: &str) -> Option<UserId> {
    parse_u64(value).map(UserId::new)
}

pub fn now_epoch() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn role_exists_in_guild(guild: Option<&Guild>, role_id: RoleId) -> bool {
    match guild {
        Some(guild) => guild.roles.contains_key(&role_id),
        None => true,
    }
}

/// Approximate JDA `Member.canInteract(Member)` using the cached guild state.
pub fn can_interact_member(guild: &Guild, self_id: UserId, member: &Member) -> bool {
    if member.user.id == self_id {
        return true;
    }
    if guild.owner_id == member.user.id {
        return guild.owner_id == self_id;
    }
    if guild.owner_id == self_id {
        return true;
    }
    let self_position = guild
        .members
        .get(&self_id)
        .map(|me| highest_role_position(guild, &me.roles))
        .unwrap_or(-1);
    let target_position = highest_role_position(guild, &member.roles);
    self_position > target_position
}

/// Approximate JDA `Member.canInteract(Role)` using the cached guild state.
pub fn can_interact_role(guild: &Guild, self_id: UserId, role_id: RoleId) -> bool {
    if guild.owner_id == self_id {
        return true;
    }
    let Some(role) = guild.roles.get(&role_id) else {
        return false;
    };
    if role.managed() {
        return false;
    }
    let self_position = guild
        .members
        .get(&self_id)
        .map(|me| highest_role_position(guild, &me.roles))
        .unwrap_or(-1);
    self_position > role.position
}

pub fn highest_role_position(guild: &Guild, roles: &[RoleId]) -> i16 {
    roles
        .iter()
        .filter_map(|id| guild.roles.get(id).map(|role| role.position))
        .max()
        .unwrap_or(-1)
}
