use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Timelike, Utc};
use chrono_tz::Europe::Warsaw;
use serde_json::{json, Value};
use serenity::all::{
    ChannelId, ChannelType, ComponentInteractionDataKind, Context, CreateAllowedMentions,
    CreateComponent, CreateMessage, CreateThread, EditMember, FullEvent, GenericChannelId, Guild,
    GuildId, Interaction, Member, Message, MessageFlags, ReactionType, Timestamp,
};
use uuid::Uuid;

use crate::core::{BoxFuture, EventHandler, EventRegistration};
use crate::models::{Workflow, WorkflowExecution};
use crate::state::state;
use crate::ui::Panel;

const MAX_EXECUTIONS: usize = 200;
const MAX_DEPTH: i32 = 5;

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

fn str_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

fn parse_int(value: &str, fallback: i64) -> i64 {
    value.trim().parse::<i64>().unwrap_or(fallback)
}

fn first_non_blank(values: &[&str]) -> String {
    crate::utils::helpers::first_non_blank(values)
}

fn parse_color(value: &str) -> u32 {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return 0xEE266F;
    }
    let raw = trimmed.trim_start_matches('#');
    u32::from_str_radix(raw, 16)
        .map(|value| value.min(0xFFFFFF))
        .unwrap_or(0xEE266F)
}

// ---------------------------------------------------------------- CRUD

fn value_text(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Number(number)) => Some(number.to_string()),
        Some(Value::Bool(flag)) => Some(flag.to_string()),
        _ => None,
    }
}

fn value_i64(value: Option<&Value>, fallback: i64) -> i64 {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|value| value as i64))
            .unwrap_or(fallback),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(fallback),
        _ => fallback,
    }
}

fn value_bool(value: Option<&Value>, fallback: bool) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0) != 0,
        _ => fallback,
    }
}

fn workflow_from_value(value: &Value) -> Option<Workflow> {
    if !value.is_object() {
        return None;
    }
    let trigger = match value.get("trigger") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(map)) => map
            .get("type")
            .or_else(|| map.get("event"))
            .or_else(|| map.get("name"))
            .or_else(|| map.get("trigger"))
            .and_then(|item| item.as_str())
            .unwrap_or("MEMBER_JOIN")
            .to_string(),
        _ => "MEMBER_JOIN".into(),
    };
    let mut workflow = Workflow {
        id: value_text(value.get("id")).unwrap_or_default(),
        guild_id: value_text(value.get("guildId")).unwrap_or_default(),
        name: value_text(value.get("name")).unwrap_or_default(),
        enabled: value_bool(value.get("enabled"), true),
        trigger,
        logic: value_text(value.get("logic")).unwrap_or_else(|| "AND".into()),
        cooldown_seconds: value_i64(value.get("cooldownSeconds"), 10) as i32,
        max_steps: value_i64(value.get("maxSteps"), 10) as i32,
        schedule: value_text(value.get("schedule")).unwrap_or_else(|| "DAILY".into()),
        schedule_time: value_text(value.get("scheduleTime")).unwrap_or_else(|| "03:00".into()),
        schedule_days: value_text(value.get("scheduleDays")).unwrap_or_default(),
        conditions: value
            .get("conditions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        actions: value
            .get("actions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        updated_at: value_i64(value.get("updatedAt"), 0),
    };
    normalize_workflow(&mut workflow);
    Some(workflow)
}

fn execution_from_value(value: &Value) -> Option<WorkflowExecution> {
    if !value.is_object() {
        return None;
    }
    let trigger = match value.get("trigger") {
        Some(Value::String(text)) => text.clone(),
        Some(other) => value_text(Some(other)).unwrap_or_default(),
        None => String::new(),
    };
    let detail = value_text(value.get("detail")).or_else(|| {
        value.get("logs").and_then(Value::as_array).map(|logs| {
            logs.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
    });
    Some(WorkflowExecution {
        id: value_text(value.get("id")).unwrap_or_default(),
        workflow_id: value_text(value.get("workflowId")).unwrap_or_default(),
        guild_id: value_text(value.get("guildId")).unwrap_or_default(),
        actor_id: value_text(value.get("actorId")).unwrap_or_default(),
        trigger,
        status: value_text(value.get("status")).unwrap_or_default(),
        detail: detail.unwrap_or_default(),
        created_at: value_i64(value.get("createdAt").or_else(|| value.get("at")), 0),
    })
}

pub fn list_workflows(guild_id: Option<&str>) -> Vec<Workflow> {
    state().workflows.read(|data| {
        data.workflows
            .iter()
            .filter_map(workflow_from_value)
            .filter(|workflow| guild_id.is_none_or(|guild| workflow.guild_id.as_str() == guild))
            .collect()
    })
}

pub fn find_workflow(id: &str) -> Option<Workflow> {
    state().workflows.read(|data| {
        data.workflows
            .iter()
            .find(|item| value_text(item.get("id")).is_some_and(|value| value == id))
            .and_then(workflow_from_value)
    })
}

pub fn save_workflow(workflow: Workflow) -> Workflow {
    let mut workflow = workflow;
    if workflow.id.trim().is_empty() {
        workflow.id = Uuid::new_v4().to_string();
    }
    workflow.updated_at = now_epoch();
    normalize_workflow(&mut workflow);
    let result = workflow.clone();
    let value = serde_json::to_value(&workflow).unwrap_or_else(|_| json!({}));
    state().workflows.write(|data| {
        let index = data.workflows.iter().position(|item| {
            value_text(item.get("id")).is_some_and(|id| id == workflow.id)
        });
        if let Some(index) = index {
            data.workflows[index] = value;
        } else {
            data.workflows.push(value);
        }
    });
    state().workflows.save();
    result
}

pub fn delete_workflow(id: &str) -> bool {
    let removed = state().workflows.write(|data| {
        let before = data.workflows.len();
        data.workflows.retain(|item| {
            !value_text(item.get("id")).is_some_and(|value| value == id)
        });
        let removed = data.workflows.len() != before;
        if removed {
            data.scheduled_runs.remove(id);
        }
        removed
    });
    if removed {
        state().workflows.save();
    }
    removed
}

pub fn executions(workflow_id: Option<&str>, limit: i32) -> Vec<WorkflowExecution> {
    let limit = limit.clamp(1, 100) as usize;
    let mut list: Vec<WorkflowExecution> = state().workflows.read(|data| {
        data.executions
            .iter()
            .filter_map(execution_from_value)
            .collect()
    });
    list.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    list.into_iter()
        .filter(|execution| {
            workflow_id.is_none_or(|id| {
                id.trim().is_empty() || id == execution.workflow_id.as_str()
            })
        })
        .take(limit)
        .collect()
}

fn normalize_workflow(workflow: &mut Workflow) {
    if workflow.name.trim().is_empty() {
        workflow.name = "Automatyzacja".into();
    }
    if workflow.trigger.trim().is_empty() {
        workflow.trigger = "MEMBER_JOIN".into();
    }
    if workflow.schedule.trim().is_empty() {
        workflow.schedule = "DAILY".into();
    }
    if !valid_schedule_time(&workflow.schedule_time) {
        workflow.schedule_time = "03:00".into();
    }
    workflow.cooldown_seconds = workflow.cooldown_seconds.clamp(1, 86400);
    workflow.max_steps = workflow.max_steps.clamp(1, 20);
    if workflow.actions.len() > 20 {
        workflow.actions.truncate(20);
    }
}

fn valid_schedule_time(value: &str) -> bool {
    let mut parts = value.split(':');
    let Some(hour) = parts.next() else {
        return false;
    };
    let Some(minute) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    if hour.is_empty() || hour.len() > 2 || !hour.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if minute.len() != 2 || !minute.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let Ok(hour_value) = hour.parse::<i32>() else {
        return false;
    };
    let Ok(minute_value) = minute.parse::<i32>() else {
        return false;
    };
    (0..=23).contains(&hour_value) && (0..=59).contains(&minute_value)
}

// ---------------------------------------------------------------- mini regex

mod mini_regex {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    #[derive(Clone)]
    pub struct Regex {
        branches: Vec<Vec<Node>>,
    }

    #[derive(Clone)]
    enum Node {
        Literal(char),
        Dot,
        Class {
            negated: bool,
            chars: Vec<char>,
            ranges: Vec<(char, char)>,
            shorthands: Vec<char>,
        },
        AnchorStart,
        AnchorEnd,
        Group(Vec<Vec<Node>>),
        Repeat(Box<Node>, usize, Option<usize>),
    }

    struct Parser {
        chars: Vec<char>,
        pos: usize,
    }

    impl Parser {
        fn peek(&self) -> Option<char> {
            self.chars.get(self.pos).copied()
        }

        fn next(&mut self) -> Option<char> {
            let ch = self.peek()?;
            self.pos += 1;
            Some(ch)
        }

        fn parse_alt(&mut self, stop_paren: bool) -> Result<Vec<Vec<Node>>, ()> {
            let mut branches = Vec::new();
            loop {
                let sequence = self.parse_seq()?;
                branches.push(sequence);
                if self.peek() == Some('|') {
                    self.pos += 1;
                    continue;
                }
                break;
            }
            if stop_paren {
                if self.next() != Some(')') {
                    return Err(());
                }
            } else if self.peek().is_some() {
                return Err(());
            }
            Ok(branches)
        }

        fn parse_seq(&mut self) -> Result<Vec<Node>, ()> {
            let mut nodes = Vec::new();
            while let Some(ch) = self.peek() {
                if ch == '|' || ch == ')' {
                    break;
                }
                let atom = self.parse_atom()?;
                let node = self.parse_quantifier(atom)?;
                nodes.push(node);
            }
            Ok(nodes)
        }

        fn parse_atom(&mut self) -> Result<Node, ()> {
            let Some(ch) = self.next() else {
                return Err(());
            };
            match ch {
                '^' => Ok(Node::AnchorStart),
                '$' => Ok(Node::AnchorEnd),
                '.' => Ok(Node::Dot),
                '(' => {
                    let branches = self.parse_alt(true)?;
                    Ok(Node::Group(branches))
                }
                '[' => self.parse_class(),
                '\\' => {
                    let Some(escaped) = self.next() else {
                        return Err(());
                    };
                    Ok(escape_node(escaped))
                }
                '*' | '+' | '?' | '{' => Err(()),
                other => Ok(Node::Literal(other)),
            }
        }

        fn parse_class(&mut self) -> Result<Node, ()> {
            let mut negated = false;
            if self.peek() == Some('^') {
                negated = true;
                self.pos += 1;
            }
            let mut chars = Vec::new();
            let mut ranges = Vec::new();
            let mut shorthands = Vec::new();
            let mut first = true;
            loop {
                let Some(ch) = self.next() else {
                    return Err(());
                };
                if ch == ']' && !first {
                    break;
                }
                first = false;
                let item = if ch == '\\' {
                    let Some(escaped) = self.next() else {
                        return Err(());
                    };
                    if matches!(escaped, 'd' | 'D' | 'w' | 'W' | 's' | 'S') {
                        shorthands.push(escaped);
                        continue;
                    }
                    escaped
                } else {
                    ch
                };
                if self.peek() == Some('-') {
                    // Range only if there is another character before the closing bracket.
                    if self.chars.get(self.pos + 1).is_some_and(|next| *next != ']') {
                        self.pos += 1;
                        let Some(mut end) = self.next() else {
                            return Err(());
                        };
                        if end == '\\' {
                            end = self.next().ok_or(())?;
                        }
                        ranges.push((item, end));
                        continue;
                    }
                }
                chars.push(item);
            }
            Ok(Node::Class {
                negated,
                chars,
                ranges,
                shorthands,
            })
        }

        fn parse_quantifier(&mut self, atom: Node) -> Result<Node, ()> {
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    Ok(Node::Repeat(Box::new(atom), 0, None))
                }
                Some('+') => {
                    self.pos += 1;
                    Ok(Node::Repeat(Box::new(atom), 1, None))
                }
                Some('?') => {
                    self.pos += 1;
                    Ok(Node::Repeat(Box::new(atom), 0, Some(1)))
                }
                Some('{') => {
                    let start = self.pos;
                    self.pos += 1;
                    let mut content = String::new();
                    while let Some(ch) = self.peek() {
                        if ch == '}' {
                            break;
                        }
                        content.push(ch);
                        self.pos += 1;
                    }
                    if self.next() != Some('}') {
                        self.pos = start;
                        return Ok(atom);
                    }
                    let mut parts = content.split(',');
                    let min_raw = parts.next().unwrap_or("");
                    let max_raw = parts.next();
                    let Ok(min) = min_raw.trim().parse::<usize>() else {
                        return Err(());
                    };
                    let max = match max_raw {
                        None => Some(min),
                        Some(text) if text.trim().is_empty() => None,
                        Some(text) => Some(text.trim().parse::<usize>().map_err(|_| ())?),
                    };
                    if max.is_some_and(|max| max < min) {
                        return Err(());
                    }
                    Ok(Node::Repeat(Box::new(atom), min, max))
                }
                _ => Ok(atom),
            }
        }
    }

    fn escape_node(escaped: char) -> Node {
        match escaped {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => Node::Class {
                negated: false,
                chars: Vec::new(),
                ranges: Vec::new(),
                shorthands: vec![escaped],
            },
            other => Node::Literal(other),
        }
    }

    fn shorthand_matches(flag: char, ch: char) -> bool {
        match flag {
            'd' => ch.is_ascii_digit(),
            'D' => !ch.is_ascii_digit(),
            'w' => ch.is_ascii_alphanumeric() || ch == '_',
            'W' => !(ch.is_ascii_alphanumeric() || ch == '_'),
            's' => ch.is_whitespace(),
            'S' => !ch.is_whitespace(),
            _ => false,
        }
    }

    fn class_matches(
        negated: bool,
        chars: &[char],
        ranges: &[(char, char)],
        shorthands: &[char],
        ch: char,
    ) -> bool {
        let mut matched = chars.contains(&ch)
            || ranges.iter().any(|(start, end)| ch >= *start && ch <= *end)
            || shorthands.iter().any(|flag| shorthand_matches(*flag, ch));
        if negated {
            matched = !matched;
        }
        matched
    }

    fn dedup_positions(mut positions: Vec<usize>, max_pos: usize) -> Vec<usize> {
        let mut seen = vec![false; max_pos + 1];
        positions.retain(|pos| {
            if *pos > max_pos || seen[*pos] {
                false
            } else {
                seen[*pos] = true;
                true
            }
        });
        positions
    }

    fn apply_node(node: &Node, text: &[char], pos: usize, out: &mut Vec<usize>) {
        match node {
            Node::Literal(expected) => {
                if text.get(pos) == Some(expected) {
                    out.push(pos + 1);
                }
            }
            Node::Dot => {
                if let Some(ch) = text.get(pos)
                    && *ch != '\n'
                    && *ch != '\r'
                {
                    out.push(pos + 1);
                }
            }
            Node::Class {
                negated,
                chars,
                ranges,
                shorthands,
            } => {
                if let Some(ch) = text.get(pos)
                    && class_matches(*negated, chars, ranges, shorthands, *ch)
                {
                    out.push(pos + 1);
                }
            }
            Node::AnchorStart => {
                if pos == 0 {
                    out.push(pos);
                }
            }
            Node::AnchorEnd => {
                if pos == text.len() {
                    out.push(pos);
                }
            }
            Node::Group(branches) => {
                for branch in branches {
                    out.extend(match_seq(branch, text, vec![pos]));
                }
            }
            Node::Repeat(inner, min, max) => {
                out.extend(apply_repeat(inner, *min, *max, text, pos));
            }
        }
    }

    fn apply_repeat(
        inner: &Node,
        min: usize,
        max: Option<usize>,
        text: &[char],
        start: usize,
    ) -> Vec<usize> {
        let limit = max.unwrap_or(text.len() + 1).min(text.len() + 2);
        let mut results = Vec::new();
        let mut current = vec![start];
        let mut count = 0usize;
        if min == 0 {
            results.push(start);
        }
        while count < limit {
            let mut next = Vec::new();
            for &pos in &current {
                apply_node(inner, text, pos, &mut next);
            }
            let next = dedup_positions(next, text.len());
            if next.is_empty() {
                break;
            }
            count += 1;
            if count >= min {
                results.extend(next.iter().copied());
            }
            let made_progress = next.iter().any(|pos| !current.contains(pos)) || next.len() > current.len();
            if !made_progress {
                if count < min {
                    results.extend(next.iter().copied());
                }
                break;
            }
            current = next;
        }
        dedup_positions(results, text.len())
    }

    fn match_seq(sequence: &[Node], text: &[char], starts: Vec<usize>) -> Vec<usize> {
        let mut current = starts;
        for node in sequence {
            let mut next = Vec::new();
            for &pos in &current {
                apply_node(node, text, pos, &mut next);
            }
            current = dedup_positions(next, text.len());
            if current.is_empty() {
                break;
            }
        }
        current
    }

    impl Regex {
        pub fn parse(pattern: &str) -> Result<Self, ()> {
            let mut parser = Parser {
                chars: pattern.chars().collect(),
                pos: 0,
            };
            let branches = parser.parse_alt(false)?;
            Ok(Self { branches })
        }

        pub fn is_match(&self, text: &str) -> bool {
            let chars: Vec<char> = text.chars().collect();
            for start in 0..=chars.len() {
                for branch in &self.branches {
                    if !match_seq(branch, &chars, vec![start]).is_empty() {
                        return true;
                    }
                }
            }
            false
        }
    }

    pub fn matches(expression: &str, content: &str) -> bool {
        static CACHE: OnceLock<Mutex<HashMap<String, Option<Regex>>>> = OnceLock::new();
        if expression.trim().is_empty() || expression.chars().count() > 200 {
            return false;
        }
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() > 128 {
            guard.clear();
        }
        let compiled = guard
            .entry(expression.to_string())
            .or_insert_with(|| Regex::parse(expression).ok());
        match compiled {
            Some(regex) => regex.is_match(content),
            None => false,
        }
    }
}

// ---------------------------------------------------------------- context

#[derive(Clone)]
struct WorkflowContext {
    #[allow(dead_code)]
    trigger: String,
    guild: Guild,
    member: Option<Member>,
    message: Option<Message>,
    channel_id: String,
    vars: HashMap<String, String>,
}

fn emoji_name(emoji: &ReactionType) -> String {
    match emoji {
        ReactionType::Custom { name, .. } => name
            .as_deref()
            .unwrap_or_default()
            .to_string(),
        ReactionType::Unicode(value) => value.to_string(),
        _ => emoji.as_data(),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_context(
    ctx: &Context,
    trigger: &str,
    guild_id: GuildId,
    actor_id: &str,
    channel_id: Option<&str>,
    explicit_member: Option<Member>,
    message: Option<Message>,
    extra: &HashMap<String, String>,
    content_override: Option<&str>,
) -> Option<WorkflowContext> {
    let guild = ctx.cache.guild(guild_id).as_deref().cloned()?;
    let member = explicit_member.or_else(|| {
        if actor_id.trim().is_empty() {
            return None;
        }
        let user_id = crate::utils::helpers::parse_user_id(actor_id)?;
        guild.members.get(&user_id).cloned()
    });
    let mut vars = extra.clone();
    vars.insert("guild.name".into(), guild.name.to_string());
    vars.insert("guild.memberCount".into(), guild.member_count.get().to_string());
    let mut active_channel_id = String::new();
    let mut channel_name = String::new();
    if let Some(channel_key) = channel_id
        && let Some(numeric) = crate::utils::helpers::parse_u64(channel_key)
    {
        let cid = ChannelId::new(numeric);
        if let Some(channel) = guild.viewable_channels.get(&cid)
            && channel.base.kind != ChannelType::Category
        {
            active_channel_id = channel_key.to_string();
            channel_name = channel.base.name.to_string();
        }
    }
    vars.insert("channel.id".into(), active_channel_id.clone());
    vars.insert("channel.name".into(), channel_name);
    vars.insert(
        "channel.mention".into(),
        if active_channel_id.is_empty() {
            String::new()
        } else {
            format!("<#{active_channel_id}>")
        },
    );
    let content = match content_override {
        Some(text) => text.to_string(),
        None => message
            .as_ref()
            .map(|message| message.content.to_string())
            .unwrap_or_default(),
    };
    vars.insert("message.content".into(), content);
    if let Some(member) = &member {
        vars.insert("user.id".into(), member.user.id.to_string());
        vars.insert("user.name".into(), member.display_name().to_string());
        vars.insert("user.mention".into(), format!("<@{}>", member.user.id));
        vars.insert(
            "user.avatar".into(),
            crate::utils::interaction::member_avatar(member),
        );
    }
    Some(WorkflowContext {
        trigger: trigger.to_string(),
        guild,
        member,
        message,
        channel_id: active_channel_id,
        vars,
    })
}

// ---------------------------------------------------------------- conditions

fn as_object(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    value.as_object()
}

fn evaluate_group(conditions: &[Value], logic: &str, context: &WorkflowContext) -> bool {
    if conditions.is_empty() {
        return true;
    }
    let or = logic.eq_ignore_ascii_case("OR");
    for condition in conditions {
        let Some(object) = as_object(condition) else {
            continue;
        };
        let mut result = evaluate_condition(object, context);
        if str_value(object.get("negate")).eq_ignore_ascii_case("true") {
            result = !result;
        }
        if or && result {
            return true;
        }
        if !or && !result {
            return false;
        }
    }
    !or
}

fn evaluate_condition(
    condition: &serde_json::Map<String, Value>,
    context: &WorkflowContext,
) -> bool {
    let kind = str_value(condition.get("type"));
    let raw_value = str_value(condition.get("value"));
    let value = crate::utils::helpers::admin_render(&raw_value, &context.vars);
    let member = context.member.as_ref();
    let message = context.message.as_ref();
    let guild = &context.guild;
    let content = message
        .map(|message| message.content.to_string())
        .unwrap_or_default();
    if kind == "group" {
        let children: Vec<Value> = condition
            .get("children")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let logic = condition
            .get("logic")
            .map(|value| str_value(Some(value)))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "AND".into());
        return evaluate_group(&children, &logic, context);
    }
    match kind.as_str() {
        "has_role" => member.is_some_and(|member| {
            member
                .roles
                .iter()
                .any(|role| role.get().to_string() == value)
        }),
        "not_role" | "not_has_role" => member.is_none_or(|member| {
            member
                .roles
                .iter()
                .all(|role| role.get().to_string() != value)
        }),
        "has_any_role" => member.is_some_and(|member| {
            let values: Vec<&str> = value
                .split([',', ';', ' '])
                .filter(|part| !part.is_empty())
                .collect();
            member
                .roles
                .iter()
                .any(|role| values.contains(&role.get().to_string().as_str()))
        }),
        "channel" => value == context.channel_id,
        "category" => {
            if context.channel_id.trim().is_empty() {
                return false;
            }
            let Some(cid) = crate::utils::helpers::parse_u64(&context.channel_id) else {
                return false;
            };
            guild
                .viewable_channels
                .get(&ChannelId::new(cid))
                .and_then(|channel| channel.parent_id)
                .map(|parent| parent.to_string())
                .as_deref()
                == Some(value.as_str())
        }
        "contains" => {
            message.is_some() && content.to_lowercase().contains(&value.to_lowercase())
        }
        "equals" => content.eq_ignore_ascii_case(&value),
        "starts_with" => content
            .to_lowercase()
            .starts_with(&value.to_lowercase()),
        "regex" => message.is_some() && mini_regex::matches(&value, &content),
        "has_attachment" => message.is_some_and(|message| !message.attachments.is_empty()),
        "account_age" => member.is_some_and(|member| {
            let created = member.user.id.created_at().unix_timestamp();
            let days = parse_int(&value, 0);
            created + days * 86_400 < Utc::now().timestamp()
        }),
        "member_count" => compare_int(guild.member_count.get() as i64, &value),
        "message_length" => {
            message.is_some() && compare_int(content.encode_utf16().count() as i64, &value)
        }
        "hour" => {
            let parts: Vec<&str> = value.split('-').collect();
            let now = Utc::now().with_timezone(&Warsaw);
            let hour = now.hour() as i64;
            let from = parse_int(parts.first().copied().unwrap_or(""), 0);
            let to = if parts.len() > 1 {
                parse_int(parts[1], 23)
            } else {
                from
            };
            hour >= from && hour <= to
        }
        "weekday" => {
            let weekday = Utc::now().with_timezone(&Warsaw).weekday();
            let name = weekday_name(weekday);
            value.eq_ignore_ascii_case(name)
        }
        "user_id" => member.is_some_and(|member| member.user.id.to_string() == value),
        "command" => value.eq_ignore_ascii_case(
            context.vars.get("command").map(String::as_str).unwrap_or(""),
        ),
        "button_id" => {
            value == context.vars.get("button.id").map(String::as_str).unwrap_or("")
        }
        "select_value" => context
            .vars
            .get("select.values")
            .map(String::as_str)
            .unwrap_or("")
            .contains(&value),
        "automod_rule" => value.eq_ignore_ascii_case(
            context.vars.get("rule").map(String::as_str).unwrap_or(""),
        ),
        _ => true,
    }
}

fn weekday_name(weekday: chrono::Weekday) -> &'static str {
    match weekday {
        chrono::Weekday::Mon => "MONDAY",
        chrono::Weekday::Tue => "TUESDAY",
        chrono::Weekday::Wed => "WEDNESDAY",
        chrono::Weekday::Thu => "THURSDAY",
        chrono::Weekday::Fri => "FRIDAY",
        chrono::Weekday::Sat => "SATURDAY",
        chrono::Weekday::Sun => "SUNDAY",
    }
}

fn compare_int(actual: i64, expression: &str) -> bool {
    if expression.trim().is_empty() {
        return false;
    }
    let text = expression.trim();
    let parse = |value: &str| value.trim().parse::<i64>();
    if let Some(rest) = text.strip_prefix(">=") {
        return parse(rest).is_ok_and(|value| actual >= value);
    }
    if let Some(rest) = text.strip_prefix("<=") {
        return parse(rest).is_ok_and(|value| actual <= value);
    }
    if let Some(rest) = text.strip_prefix('>') {
        return parse(rest).is_ok_and(|value| actual > value);
    }
    if let Some(rest) = text.strip_prefix('<') {
        return parse(rest).is_ok_and(|value| actual < value);
    }
    if let Some(rest) = text.strip_prefix('=') {
        return parse(rest).is_ok_and(|value| actual == value);
    }
    parse(text).is_ok_and(|value| actual > value)
}

fn conditions_match(workflow: &Workflow, context: &WorkflowContext) -> bool {
    evaluate_group(&workflow.conditions, &workflow.logic, context)
}

// ---------------------------------------------------------------- execution

fn record_execution(
    workflow: &Workflow,
    guild_id: GuildId,
    member: Option<&Member>,
    status: &str,
    detail: &str,
) {
    let execution = WorkflowExecution {
        id: Uuid::new_v4().to_string(),
        workflow_id: workflow.id.clone(),
        guild_id: guild_id.to_string(),
        actor_id: member.map(|m| m.user.id.to_string()).unwrap_or_default(),
        trigger: workflow.trigger.clone(),
        status: status.to_string(),
        detail: detail.to_string(),
        created_at: now_epoch(),
    };
    let value = serde_json::to_value(&execution).unwrap_or_else(|_| json!({}));
    state().workflows.write(|data| {
        data.executions.insert(0, value);
        data.executions.truncate(MAX_EXECUTIONS);
    });
}

async fn send_panel_no_mentions(
    ctx: &Context,
    channel_id: GenericChannelId,
    panel: Panel,
) -> Result<(), serenity::Error> {
    let mut panel = panel;
    let files = panel.take_files();
    let container = panel.into_container();
    let mut message = CreateMessage::new()
        .flags(MessageFlags::IS_COMPONENTS_V2)
        .components(vec![CreateComponent::Container(container)])
        .allowed_mentions(CreateAllowedMentions::new());
    if !files.is_empty() {
        message = message.files(files);
    }
    channel_id.send_message(&ctx.http, message).await.map(|_| ())
}

fn is_text_channel(guild: &Guild, id: u64) -> bool {
    guild
        .viewable_channels
        .get(&ChannelId::new(id))
        .is_some_and(|channel| {
            matches!(
                channel.base.kind,
                ChannelType::Text | ChannelType::News
            )
        })
}

fn self_id(ctx: &Context) -> serenity::all::UserId {
    ctx.cache.current_user().id
}

#[allow(clippy::too_many_arguments)]
async fn execute_action(
    ctx: &Context,
    workflow: &Workflow,
    action: &serde_json::Map<String, Value>,
    context: &WorkflowContext,
    depth: i32,
) {
    let kind = str_value(action.get("type"));
    let vars = &context.vars;
    let target =
        crate::utils::helpers::admin_render(&str_value(action.get("target")), vars);
    let content =
        crate::utils::helpers::admin_render(&str_value(action.get("content")), vars);
    let guild = &context.guild;
    let guild_id = guild.id;
    let member = context.member.as_ref();
    match kind.as_str() {
        "send_message" => {
            if let Some(id) = crate::utils::helpers::parse_u64(&target)
                && is_text_channel(guild, id)
                && let Err(error) = GenericChannelId::new(id)
                    .send_message(&ctx.http, CreateMessage::new().content(content))
                    .await
            {
                tracing::error!("[Workflow] Wiadomość: {error}");
            }
        }
        "send_panel" => {
            if let Some(id) = crate::utils::helpers::parse_u64(&target)
                && is_text_channel(guild, id)
            {
                let color = parse_color(&str_value(action.get("color")));
                let text = if content.trim().is_empty() {
                    "## Automatyzacja".to_string()
                } else {
                    content
                };
                let panel = Panel::new("", color).text(text).small(&workflow.name);
                if let Err(error) =
                    send_panel_no_mentions(ctx, GenericChannelId::new(id), panel).await
                {
                    tracing::error!("[Workflow] Panel: {error}");
                }
            }
        }
        "notify_admin" => {
            let settings = state().settings_shared();
            let id = first_non_blank(&[
                settings.message_log_delete_channel.as_str(),
                settings.mod_log_channel.as_str(),
                settings.log_channel.as_str(),
            ]);
            if let Some(id) = crate::utils::helpers::parse_u64(&id)
                && is_text_channel(guild, id)
                && let Err(error) = GenericChannelId::new(id)
                    .send_message(&ctx.http, CreateMessage::new().content(content))
                    .await
            {
                tracing::error!("[Workflow] Powiadomienie: {error}");
            }
        }
        "add_role" | "remove_role" => {
            let Some(role_id) = crate::utils::helpers::parse_role_id(&target) else {
                return;
            };
            if !guild.roles.contains_key(&role_id) {
                return;
            }
            let Some(member) = member else {
                return;
            };
            if !crate::utils::helpers::can_interact_role(guild, self_id(ctx), role_id) {
                return;
            }
            let result = if kind == "add_role" {
                guild_id
                    .add_member_role(&ctx.http, member.user.id, role_id, None)
                    .await
            } else {
                guild_id
                    .remove_member_role(&ctx.http, member.user.id, role_id, None)
                    .await
            };
            if let Err(error) = result {
                tracing::error!("[Workflow] Rola: {error}");
            }
        }
        "dm" => {
            if let Some(member) = member
                && let Ok(channel) = member.user.create_dm_channel(&ctx.http).await
                && let Err(error) = channel
                    .id
                    .widen()
                    .send_message(&ctx.http, CreateMessage::new().content(content))
                    .await
            {
                tracing::error!("[Workflow] DM: {error}");
            }
        }
        "create_thread" => {
            if let Some(id) = crate::utils::helpers::parse_u64(&target)
                && is_text_channel(guild, id)
            {
                let title = first_non_blank(&[content.as_str(), "Workflow"]);
                let title: String = title.chars().take(80).collect();
                if let Err(error) = ChannelId::new(id)
                    .create_thread(
                        &ctx.http,
                        CreateThread::new(title).kind(ChannelType::PublicThread),
                    )
                    .await
                {
                    tracing::error!("[Workflow] Wątek: {error}");
                }
            }
        }
        "call_workflow" => {
            if let Some(next) = find_workflow(&target)
                && next.enabled
            {
                execute_workflow(ctx, next, context, depth + 1).await;
            }
        }
        "delete_message" => {
            if let Some(message) = &context.message
                && let Err(error) = message.delete(&ctx.http).await
            {
                tracing::error!("[Workflow] Usuwanie wiadomości: {error}");
            }
        }
        "timeout_member" => {
            if let Some(member) = member
                && crate::utils::helpers::can_interact_member(guild, self_id(ctx), member)
            {
                let seconds = parse_int(&content, 600).clamp(60, 2_419_200);
                if let Ok(until) = Timestamp::from_unix_timestamp(Utc::now().timestamp() + seconds)
                {
                    let builder = EditMember::new().disable_communication_until(until);
                    if let Err(error) = guild_id
                        .edit_member(&ctx.http, member.user.id, builder)
                        .await
                    {
                        tracing::error!("[Workflow] Timeout: {error}");
                    }
                }
            }
        }
        "add_reaction" => {
            if let Some(message) = &context.message
                && !content.trim().is_empty()
                && let Ok(emoji) = content.trim().parse::<ReactionType>()
                && let Err(error) = message.react(&ctx.http, emoji).await
            {
                tracing::error!("[Workflow] Reakcja: {error}");
            }
        }
        "log" => tracing::info!("[Workflow] {content}"),
        _ => {}
    }
}

fn execute_workflow<'a>(
    ctx: &'a Context,
    workflow: Workflow,
    context: &'a WorkflowContext,
    depth: i32,
) -> BoxFuture<'a, ()> {
    Box::pin(async move {
        let guild_id = context.guild.id;
        if depth > MAX_DEPTH {
            record_execution(
                &workflow,
                guild_id,
                context.member.as_ref(),
                "failed",
                "Przekroczono limit zagniezdzenia.",
            );
            return;
        }
        let mut steps = 0usize;
        let max_steps = workflow.max_steps.clamp(1, 20) as usize;
        for action in &workflow.actions {
            let current = steps;
            steps += 1;
            if current >= max_steps {
                break;
            }
            let Some(object) = action.as_object() else {
                continue;
            };
            execute_action(ctx, &workflow, object, context, depth).await;
        }
        record_execution(
            &workflow,
            guild_id,
            context.member.as_ref(),
            "success",
            &format!("Wykonano {steps} akcji."),
        );
    })
}

// ---------------------------------------------------------------- triggers

fn cooldowns() -> &'static std::sync::Mutex<HashMap<String, i64>> {
    static COOLDOWNS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, i64>>> =
        std::sync::OnceLock::new();
    COOLDOWNS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn spawn_execute(
    ctx: &Context,
    workflow: Workflow,
    context: WorkflowContext,
) {
    static BUDGET: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(32);
    let ctx_owned = ctx.clone();
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    let Ok(permit) = BUDGET.try_acquire() else {
        crate::metrics::metrics()
            .workflow_dropped
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tracing::warn!("[Workflows] Limit rownoleglych wykonan osiagniety - pomijam workflow.");
        return;
    };
    tokio::spawn(async move {
        let _permit = permit;
        execute_workflow(&ctx_owned, workflow, &context, 0).await;
    });
}

#[allow(clippy::too_many_arguments)]
fn dispatch_trigger(
    ctx: &Context,
    trigger: &str,
    guild_id: GuildId,
    actor_id: &str,
    channel_id: Option<&str>,
    explicit_member: Option<Member>,
    message: Option<&Message>,
    extra: HashMap<String, String>,
    content_override: Option<&str>,
) {
    let guild_key = guild_id.to_string();
    let has_matching = state().workflows.read(|data| {
        data.workflows.iter().any(|item| {
            let enabled = item.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            if !enabled {
                return false;
            }
            let trigger_matches = value_text(item.get("trigger")).is_some_and(|value| value == trigger);
            if !trigger_matches {
                return false;
            }
            value_text(item.get("guildId")).is_none_or(|guild| guild == guild_key)
        })
    });
    if !has_matching {
        return;
    }
    let Some(context) = build_context(
        ctx,
        trigger,
        guild_id,
        actor_id,
        channel_id,
        explicit_member,
        message.cloned(),
        &extra,
        content_override,
    ) else {
        return;
    };
    let workflows = list_workflows(Some(guild_key.as_str()));
    for workflow in workflows {
        if !workflow.enabled || workflow.trigger.as_str() != trigger {
            continue;
        }
        let key = format!(
            "{}:{}:{}",
            workflow.id,
            actor_id,
            channel_id.unwrap_or("null")
        );
        let now = now_millis();
        {
            let mut map = cooldowns().lock().unwrap_or_else(|e| e.into_inner());
            if map.len() > 10_000 {
                map.retain(|_, time| now - *time <= 3_600_000);
            }
            let last = map.get(&key).copied().unwrap_or(0);
            if now - last < (workflow.cooldown_seconds.max(1) as i64) * 1000 {
                continue;
            }
            if !conditions_match(&workflow, &context) {
                continue;
            }
            map.insert(key, now);
        }
        spawn_execute(ctx, workflow, context.clone());
    }
}

/// Public trigger entry point used by other modules (custom commands, automod, tickets).
pub fn trigger_event(
    trigger: &str,
    guild_id: &str,
    actor_id: &str,
    channel_id: Option<&str>,
    extra: HashMap<String, String>,
) {
    let Some(ctx) = crate::runtime::context() else {
        return;
    };
    let Some(guild_id) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return;
    };
    dispatch_trigger(
        ctx,
        trigger,
        guild_id,
        actor_id,
        channel_id,
        None,
        None,
        extra,
        None,
    );
}

// ---------------------------------------------------------------- public test / manual

pub fn test_workflow(
    workflow: &Workflow,
    guild_id: &str,
    user_id: &str,
    channel_id: &str,
    content: &str,
) -> Value {
    let Some(ctx) = crate::runtime::context() else {
        return json!({ "ok": false, "error": "Brak serwera." });
    };
    let Some(guild_id) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return json!({ "ok": false, "error": "Brak serwera." });
    };
    let Some(context) = build_context(
        ctx,
        "TEST",
        guild_id,
        user_id,
        if channel_id.trim().is_empty() {
            None
        } else {
            Some(channel_id)
        },
        None,
        None,
        &HashMap::new(),
        Some(content),
    ) else {
        return json!({ "ok": false, "error": "Brak serwera." });
    };
    let matched = conditions_match(workflow, &context);
    json!({
        "ok": true,
        "matched": matched,
        "actions": workflow.actions.len(),
        "message": if matched {
            "Warunki spelnione. Tryb testowy nie wykonuje akcji."
        } else {
            "Warunki nie zostaly spelnione."
        }
    })
}

pub fn run_now(id: &str, guild_id: &str, actor_id: &str) -> bool {
    let Some(workflow) = find_workflow(id) else {
        return false;
    };
    if workflow.guild_id.as_str() != guild_id || !workflow.enabled {
        return false;
    }
    let Some(ctx) = crate::runtime::context() else {
        return false;
    };
    let Some(gid) = crate::utils::helpers::parse_guild_id(guild_id) else {
        return false;
    };
    let Some(context) = build_context(
        ctx,
        "MANUAL",
        gid,
        actor_id,
        None,
        None,
        None,
        &HashMap::new(),
        None,
    ) else {
        return false;
    };
    spawn_execute(ctx, workflow, context);
    true
}

// ---------------------------------------------------------------- scheduler

fn parse_schedule_time(value: &str) -> (u32, u32) {
    let Some((hour_raw, minute_raw)) = value.split_once(':') else {
        return (3, 0);
    };
    let Ok(hour) = hour_raw.trim().parse::<i64>() else {
        return (3, 0);
    };
    let Ok(minute) = minute_raw.trim().parse::<i64>() else {
        return (3, 0);
    };
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return (3, 0);
    }
    (hour as u32, minute as u32)
}

fn on_day(days: &str, value: i64) -> bool {
    if days.trim().is_empty() {
        return true;
    }
    for part in days
        .split([',', ';', ' '])
        .filter(|part| !part.trim().is_empty())
    {
        if let Ok(number) = part.trim().parse::<i64>() {
            if number == value {
                return true;
            }
        } else {
            let number = match part.trim().to_uppercase().as_str() {
                "MONDAY" => Some(1),
                "TUESDAY" => Some(2),
                "WEDNESDAY" => Some(3),
                "THURSDAY" => Some(4),
                "FRIDAY" => Some(5),
                "SATURDAY" => Some(6),
                "SUNDAY" => Some(7),
                _ => None,
            };
            if number == Some(value) {
                return true;
            }
        }
    }
    false
}

fn after_daily_target<Tz: chrono::TimeZone>(
    last: i64,
    zone_now: &chrono::DateTime<Tz>,
    workflow: &Workflow,
) -> bool {
    let (hour, minute) = parse_schedule_time(&workflow.schedule_time);
    let Some(target_local) = zone_now
        .date_naive()
        .and_hms_opt(hour, minute, 0)
    else {
        return false;
    };
    let Some(target) = target_local.and_local_timezone(Warsaw).single() else {
        return false;
    };
    let target_ms = target.timestamp() * 1000;
    zone_now.timestamp_millis() >= target_ms && last < target_ms
}

fn is_due(workflow: &Workflow, now_ms: i64, last: i64) -> bool {
    let Some(zone_now) = chrono::DateTime::from_timestamp_millis(now_ms)
        .map(|utc| utc.with_timezone(&Warsaw))
    else {
        return false;
    };
    let schedule = workflow.schedule.to_uppercase();
    match schedule.as_str() {
        "EVERY_15M" => now_ms - last >= 15 * 60_000,
        "EVERY_HOUR" => now_ms - last >= 60 * 60_000,
        "DAILY" => after_daily_target(last, &zone_now, workflow),
        "WEEKLY" => {
            on_day(
                &workflow.schedule_days,
                zone_now.weekday().num_days_from_monday() as i64 + 1,
            ) && after_daily_target(last, &zone_now, workflow)
        }
        "MONTHLY" => {
            on_day(&workflow.schedule_days, zone_now.day() as i64)
                && after_daily_target(last, &zone_now, workflow)
        }
        _ => false,
    }
}

pub async fn schedule_tick() {
    let Some(ctx) = crate::runtime::context() else {
        return;
    };
    let now = now_millis();
    let due: Vec<Workflow> = {
        let candidates: Vec<(Workflow, i64)> = state().workflows.read(|data| {
            data.workflows
                .iter()
                .filter_map(workflow_from_value)
                .filter(|workflow| workflow.enabled && workflow.trigger.as_str() == "SCHEDULED")
                .map(|workflow| {
                    let last = data
                        .scheduled_runs
                        .get(&workflow.id)
                        .copied()
                        .unwrap_or(0);
                    (workflow, last)
                })
                .collect()
        });
        let mut due = Vec::new();
        for (workflow, last) in candidates {
            if is_due(&workflow, now, last) {
                due.push(workflow);
            }
        }
        if !due.is_empty() {
            state().workflows.write(|data| {
                for workflow in &due {
                    data.scheduled_runs.insert(workflow.id.clone(), now);
                }
            });
            state().workflows.save();
        }
        due
    };
    for workflow in due {
        let Some(guild_id) = crate::utils::helpers::parse_guild_id(&workflow.guild_id) else {
            continue;
        };
        let Some(context) = build_context(
            ctx,
            "SCHEDULED",
            guild_id,
            "",
            None,
            None,
            None,
            &HashMap::new(),
            None,
        ) else {
            continue;
        };
        spawn_execute(ctx, workflow, context);
    }
}

// ---------------------------------------------------------------- event handler

fn member_roles_set(member: &Member) -> HashSet<u64> {
    member.roles.iter().map(|role| role.get()).collect()
}

pub struct WorkflowHandler;

impl EventHandler for WorkflowHandler {
    fn events(&self) -> &'static [crate::core::EventKind] {
        use crate::core::EventKind::*;
        &[GuildMemberAddition, GuildMemberRemoval, GuildMemberUpdate, InteractionCreate, Message, MessageDelete, MessageUpdate, ReactionAdd, ReactionRemove, VoiceStateUpdate]
    }
    fn handle<'a>(&'a self, ctx: &'a Context, event: &'a FullEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            match event {
                FullEvent::GuildMemberAddition { new_member, .. } => {
                    dispatch_trigger(
                        ctx,
                        "MEMBER_JOIN",
                        new_member.guild_id,
                        &new_member.user.id.to_string(),
                        None,
                        Some(new_member.clone()),
                        None,
                        HashMap::new(),
                        None,
                    );
                }
                FullEvent::GuildMemberRemoval {
                    guild_id,
                    user,
                    member_data_if_available,
                    ..
                } => {
                    dispatch_trigger(
                        ctx,
                        "MEMBER_LEAVE",
                        *guild_id,
                        &user.id.to_string(),
                        None,
                        member_data_if_available.clone(),
                        None,
                        HashMap::new(),
                        None,
                    );
                }
                FullEvent::Message { new_message, .. } => {
                    let Some(guild_id) = new_message.guild_id else {
                        return;
                    };
                    if new_message.author.bot() {
                        return;
                    }
                    let channel_key = new_message.channel_id.to_string();
                    dispatch_trigger(
                        ctx,
                        "MESSAGE_CREATE",
                        guild_id,
                        &new_message.author.id.to_string(),
                        Some(channel_key.as_str()),
                        None,
                        Some(new_message),
                        HashMap::new(),
                        None,
                    );
                }
                FullEvent::MessageDelete {
                    channel_id,
                    guild_id: Some(guild_id),
                    ..
                } => {
                    let channel_key = channel_id.to_string();
                    dispatch_trigger(
                        ctx,
                        "MESSAGE_DELETE",
                        *guild_id,
                        "",
                        Some(channel_key.as_str()),
                        None,
                        None,
                        HashMap::new(),
                        None,
                    );
                }
                FullEvent::MessageUpdate { event, .. } => {
                    let message = &event.message;
                    let Some(guild_id) = message.guild_id else {
                        return;
                    };
                    if message.author.bot() {
                        return;
                    }
                    let channel_key = message.channel_id.to_string();
                    dispatch_trigger(
                        ctx,
                        "MESSAGE_EDIT",
                        guild_id,
                        &message.author.id.to_string(),
                        Some(channel_key.as_str()),
                        None,
                        Some(message),
                        HashMap::new(),
                        None,
                    );
                }
                FullEvent::VoiceStateUpdate { old, new, .. } => {
                    let Some(guild_id) = new
                        .guild_id
                        .or_else(|| old.as_ref().and_then(|state| state.guild_id))
                    else {
                        return;
                    };
                    let left = old.as_ref().and_then(|state| state.channel_id);
                    let joined = new.channel_id;
                    if left == joined {
                        return;
                    }
                    let kind = if left.is_none() {
                        "VOICE_JOIN"
                    } else if joined.is_none() {
                        "VOICE_LEAVE"
                    } else {
                        "VOICE_MOVE"
                    };
                    let channel = joined.or(left).map(|id| id.to_string());
                    let mut extra = HashMap::new();
                    extra.insert("voice.type".into(), kind.to_string());
                    dispatch_trigger(
                        ctx,
                        kind,
                        guild_id,
                        &new.user_id.to_string(),
                        channel.as_deref(),
                        None,
                        None,
                        extra,
                        None,
                    );
                }
                FullEvent::GuildMemberUpdate {
                    old_if_available,
                    new,
                    event: update,
                    ..
                } => {
                    let Some(old_member) = old_if_available.as_ref() else {
                        return;
                    };
                    let new_roles = new
                        .as_ref()
                        .map(member_roles_set)
                        .unwrap_or_else(|| {
                            update
                                .roles
                                .iter()
                                .map(|role| role.get())
                                .collect::<HashSet<_>>()
                        });
                    let old_roles = member_roles_set(old_member);
                    if let Some(added) = new_roles.difference(&old_roles).next() {
                        let mut extra = HashMap::new();
                        extra.insert("role.id".into(), added.to_string());
                        dispatch_trigger(
                            ctx,
                            "ROLE_ADDED",
                            update.guild_id,
                            &update.user.id.to_string(),
                            None,
                            new.clone(),
                            None,
                            extra,
                            None,
                        );
                    }
                    if let Some(removed) = old_roles.difference(&new_roles).next() {
                        let mut extra = HashMap::new();
                        extra.insert("role.id".into(), removed.to_string());
                        dispatch_trigger(
                            ctx,
                            "ROLE_REMOVED",
                            update.guild_id,
                            &update.user.id.to_string(),
                            None,
                            new.clone(),
                            None,
                            extra,
                            None,
                        );
                    }
                }
                FullEvent::ReactionAdd { add_reaction, .. } => {
                    handle_reaction(ctx, add_reaction, "REACTION_ADD");
                }
                FullEvent::ReactionRemove { removed_reaction, .. } => {
                    handle_reaction(ctx, removed_reaction, "REACTION_REMOVE");
                }
                FullEvent::InteractionCreate { interaction, .. } => {
                    let Interaction::Component(component) = interaction else {
                        return;
                    };
                    let Some(guild_id) = component.guild_id else {
                        return;
                    };
                    match &component.data.kind {
                        ComponentInteractionDataKind::Button => {
                            let mut extra = HashMap::new();
                            extra.insert(
                                "button.id".into(),
                                component.data.custom_id.to_string(),
                            );
                            extra.insert("message.id".into(), component.message.id.to_string());
                            let channel_key = component.channel_id.to_string();
                            dispatch_trigger(
                                ctx,
                                "BUTTON_CLICK",
                                guild_id,
                                &component.user.id.to_string(),
                                Some(channel_key.as_str()),
                                None,
                                None,
                                extra,
                                None,
                            );
                        }
                        ComponentInteractionDataKind::StringSelect { values } => {
                            let mut extra = HashMap::new();
                            extra.insert(
                                "select.id".into(),
                                component.data.custom_id.to_string(),
                            );
                            extra.insert(
                                "select.values".into(),
                                values
                                    .iter()
                                    .map(|value| value.to_string())
                                    .collect::<Vec<_>>()
                                    .join(","),
                            );
                            let channel_key = component.channel_id.to_string();
                            dispatch_trigger(
                                ctx,
                                "SELECT_CHOICE",
                                guild_id,
                                &component.user.id.to_string(),
                                Some(channel_key.as_str()),
                                None,
                                None,
                                extra,
                                None,
                            );
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        })
    }
}

fn handle_reaction(ctx: &Context, reaction: &serenity::all::Reaction, trigger: &str) {
    let Some(guild_id) = reaction.guild_id else {
        return;
    };
    let Some(user_id) = reaction.user_id else {
        return;
    };
    if let Some(member) = &reaction.member
        && member.user.bot()
    {
        return;
    }
    if ctx.cache.guild(guild_id).is_some_and(|guild| {
        guild
            .members
            .get(&user_id)
            .is_some_and(|member| member.user.bot())
    }) {
        return;
    }
    let mut extra = HashMap::new();
    extra.insert("reaction".into(), emoji_name(&reaction.emoji));
    let channel_key = reaction.channel_id.to_string();
    dispatch_trigger(
        ctx,
        trigger,
        guild_id,
        &user_id.to_string(),
        Some(channel_key.as_str()),
        None,
        None,
        extra,
        None,
    );
}

inventory::submit! {
    EventRegistration {
        create: || Box::new(WorkflowHandler) as Box<dyn EventHandler>,
    }
}
