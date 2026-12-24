use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QuizStats {
    pub answered: i64,
    pub points: i64,
    pub streak: i32,
    pub best: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Suggestion {
    pub author: String,
    pub content: String,
    pub status: String,
    pub timestamp: i64,
    pub upvotes: HashSet<String>,
    pub downvotes: HashSet<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PollStored {
    pub question: String,
    pub options: Vec<String>,
    pub votes: Vec<Vec<String>>,
    pub author: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GiveawayStored {
    pub channel_id: String,
    pub prize: String,
    pub organizer: String,
    pub end_unix: i64,
    pub participants: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GiveawayHistory {
    pub id: String,
    pub channel_id: String,
    pub prize: String,
    pub organizer: String,
    pub winner: String,
    pub end_unix: i64,
    pub finished_at: i64,
    pub participants: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Announcement {
    pub message_id: String,
    pub text: String,
    pub spec: String,
    pub panel: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WarningEntry {
    pub moderator: String,
    pub reason: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InviteEntry {
    pub regular: i32,
    pub leaves: i32,
    pub bonus: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InviteStored {
    pub users: HashMap<String, InviteEntry>,
    #[serde(rename = "joinedVia")]
    pub joined_via: HashMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomCommandArgument {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub description: String,
    pub required: bool,
    pub choices: Vec<String>,
}

impl Default for CustomCommandArgument {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: "STRING".into(),
            description: String::new(),
            required: false,
            choices: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomCommand {
    pub id: String,
    pub guild_id: String,
    pub name: String,
    pub description: String,
    pub response: String,
    pub ephemeral: bool,
    pub enabled: bool,
    pub use_components: bool,
    pub required_role: String,
    pub allowed_channel: String,
    pub cooldown_seconds: i32,
    pub arguments: Vec<CustomCommandArgument>,
    pub updated_at: i64,
}

impl Default for CustomCommand {
    fn default() -> Self {
        Self {
            id: String::new(),
            guild_id: String::new(),
            name: String::new(),
            description: String::new(),
            response: String::new(),
            ephemeral: false,
            enabled: true,
            use_components: false,
            required_role: String::new(),
            allowed_channel: String::new(),
            cooldown_seconds: 5,
            arguments: Vec::new(),
            updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomCommandState {
    pub commands: Vec<CustomCommand>,
}

impl CustomCommand {
    pub fn enabled_default() -> bool {
        true
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoModRule {
    #[serde(rename = "type")]
    pub kind: String,
    pub enabled: bool,
    pub action: String,
    pub threshold: i32,
    #[serde(rename = "durationSeconds")]
    pub duration_seconds: i32,
}

impl Default for AutoModRule {
    fn default() -> Self {
        Self {
            kind: "spam".into(),
            enabled: true,
            action: "delete".into(),
            threshold: 5,
            duration_seconds: 600,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoModIncident {
    pub id: String,
    pub guild_id: String,
    pub user_id: String,
    pub channel_id: String,
    pub rule: String,
    pub action: String,
    pub detail: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoModState {
    pub enabled: bool,
    pub log_channel_id: String,
    pub banned_words: Vec<String>,
    pub excluded_channels: Vec<String>,
    pub excluded_roles: Vec<String>,
    pub rules: Vec<AutoModRule>,
    pub incidents: Vec<AutoModIncident>,
}

impl Default for AutoModState {
    fn default() -> Self {
        Self {
            enabled: true,
            log_channel_id: String::new(),
            banned_words: Vec::new(),
            excluded_channels: Vec::new(),
            excluded_roles: Vec::new(),
            rules: default_automod_rules(),
            incidents: Vec::new(),
        }
    }
}

pub fn default_automod_rules() -> Vec<AutoModRule> {
    [
        ("banned_words", 1),
        ("invites", 1),
        ("links", 3),
        ("mentions", 5),
        ("caps", 70),
        ("spam", 5),
    ]
    .into_iter()
    .map(|(kind, threshold)| AutoModRule {
        kind: kind.to_string(),
        enabled: true,
        action: "delete".into(),
        threshold,
        duration_seconds: 600,
    })
    .collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PostacClaim {
    pub character_id: u64,
    pub name: String,
    pub native_name: String,
    pub anime: String,
    pub image: String,
    pub site_url: String,
    pub role: String,
    pub claimed_at: i64,
}

pub type QuizMap = HashMap<String, QuizStats>;
pub type SuggestionMap = HashMap<String, Suggestion>;
pub type PollMap = HashMap<String, PollStored>;
pub type GiveawayMap = HashMap<String, GiveawayStored>;
pub type GiveawayHistoryMap = HashMap<String, GiveawayHistory>;
pub type BroadcastMap = HashMap<String, Announcement>;
pub type WarningMap = HashMap<String, Vec<WarningEntry>>;
pub type PostacMap = HashMap<String, PostacClaim>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Workflow {
    pub id: String,
    pub guild_id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: String,
    pub logic: String,
    pub cooldown_seconds: i32,
    pub max_steps: i32,
    pub schedule: String,
    pub schedule_time: String,
    pub schedule_days: String,
    pub conditions: Vec<Value>,
    pub actions: Vec<Value>,
    pub updated_at: i64,
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            id: String::new(),
            guild_id: String::new(),
            name: String::new(),
            enabled: true,
            trigger: "MEMBER_JOIN".into(),
            logic: "AND".into(),
            cooldown_seconds: 10,
            max_steps: 10,
            schedule: "DAILY".into(),
            schedule_time: "03:00".into(),
            schedule_days: String::new(),
            conditions: Vec::new(),
            actions: Vec::new(),
            updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkflowExecution {
    pub id: String,
    pub workflow_id: String,
    pub guild_id: String,
    pub actor_id: String,
    pub trigger: String,
    pub status: String,
    pub detail: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkflowState {
    pub workflows: Vec<Value>,
    pub executions: Vec<Value>,
    pub scheduled_runs: HashMap<String, i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ErrorState {
    pub errors: Vec<Value>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Backup {
    pub id: String,
    pub guild_id: String,
    pub label: String,
    pub created_at: i64,
    pub author: String,
    pub schema_version: i32,
    pub bytes: i64,
    pub sha256: String,
    pub status: String,
    pub items: Vec<String>,
    #[serde(rename = "auto")]
    pub is_auto: bool,
}

impl Default for Backup {
    fn default() -> Self {
        Self {
            id: String::new(),
            guild_id: String::new(),
            label: String::new(),
            created_at: 0,
            author: String::new(),
            schema_version: 2,
            bytes: 0,
            sha256: String::new(),
            status: "completed".into(),
            items: Vec::new(),
            is_auto: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupSettings {
    pub enabled: bool,
    pub frequency: String,
    pub hour: i32,
    pub minute: i32,
    pub retention: i32,
    pub max_backups: i32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            frequency: "DAILY".into(),
            hour: 3,
            minute: 0,
            retention: 7,
            max_backups: 20,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupState {
    pub backups: Vec<Backup>,
    pub settings: BackupSettings,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JobState {
    pub jobs: Vec<Value>,
}
