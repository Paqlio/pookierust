use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use chrono_tz::Europe::Warsaw;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::json::JsonData;

// ------------------------------------------------------------------ czas / strefa

pub fn warsaw_now() -> DateTime<chrono_tz::Tz> {
    Utc::now().with_timezone(&Warsaw)
}

pub fn warsaw_today() -> NaiveDate {
    warsaw_now().date_naive()
}

pub fn warsaw_date_hour(timestamp_secs: i64) -> Option<(NaiveDate, i32)> {
    DateTime::from_timestamp(timestamp_secs, 0).map(|dt| {
        let zoned = dt.with_timezone(&Warsaw);
        (zoned.date_naive(), zoned.hour() as i32)
    })
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

fn parse_date_or_today(value: &str) -> NaiveDate {
    parse_date(value).unwrap_or_else(warsaw_today)
}

fn year_month_key(date: NaiveDate) -> String {
    format!("{:04}-{:02}", date.year(), date.month())
}

fn parse_year_month(value: &str) -> Option<(i32, u32)> {
    let (year, month) = value.trim().split_once('-')?;
    let year = year.parse::<i32>().ok()?;
    let month = month.parse::<u32>().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    Some((year, month))
}

fn month_start(year: i32, month: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, 1)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2000, 1, 1).unwrap())
}

fn next_month(year: i32, month: u32) -> (i32, u32) {
    if month >= 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    }
}

fn previous_month(year: i32, month: u32) -> (i32, u32) {
    if month <= 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    }
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    date - Duration::days(date.weekday().num_days_from_monday() as i64)
}

// ------------------------------------------------------------------ okresy

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeriodType {
    Today,
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
    ThisYear,
    LastYear,
    All,
    CustomMonth,
    CustomRange,
}

impl PeriodType {
    pub fn name(self) -> &'static str {
        match self {
            PeriodType::Today => "TODAY",
            PeriodType::ThisWeek => "THIS_WEEK",
            PeriodType::LastWeek => "LAST_WEEK",
            PeriodType::ThisMonth => "THIS_MONTH",
            PeriodType::LastMonth => "LAST_MONTH",
            PeriodType::ThisYear => "THIS_YEAR",
            PeriodType::LastYear => "LAST_YEAR",
            PeriodType::All => "ALL",
            PeriodType::CustomMonth => "CUSTOM_MONTH",
            PeriodType::CustomRange => "CUSTOM_RANGE",
        }
    }

    pub fn uses_monthly(self) -> bool {
        matches!(
            self,
            PeriodType::ThisMonth
                | PeriodType::LastMonth
                | PeriodType::CustomMonth
                | PeriodType::ThisYear
                | PeriodType::LastYear
                | PeriodType::All
        )
    }

    pub fn is_current(self) -> bool {
        matches!(
            self,
            PeriodType::Today | PeriodType::ThisWeek | PeriodType::ThisMonth | PeriodType::ThisYear
        )
    }
}

const MONTHS_PL: [&str; 12] = [
    "Styczeń",
    "Luty",
    "Marzec",
    "Kwiecień",
    "Maj",
    "Czerwiec",
    "Lipiec",
    "Sierpień",
    "Wrzesień",
    "Październik",
    "Listopad",
    "Grudzień",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalyticsPeriod {
    pub kind: PeriodType,
    pub start: NaiveDate,
    pub end_exclusive: NaiveDate,
    pub label: String,
    pub key: String,
}

impl AnalyticsPeriod {
    fn new(
        kind: PeriodType,
        start: NaiveDate,
        end_exclusive: NaiveDate,
        label: String,
        key: String,
    ) -> Self {
        Self {
            kind,
            start,
            end_exclusive,
            label,
            key,
        }
    }

    pub fn contains(&self, date: NaiveDate) -> bool {
        date >= self.start && date < self.end_exclusive
    }

    pub fn contains_month(&self, year_month: &str) -> bool {
        let Some((year, month)) = parse_year_month(year_month) else {
            return false;
        };
        self.contains(month_start(year, month))
    }

    pub fn uses_monthly(&self) -> bool {
        self.kind.uses_monthly()
    }

    pub fn is_current(&self) -> bool {
        self.kind.is_current()
    }

    pub fn previous(&self) -> Option<AnalyticsPeriod> {
        match self.kind {
            PeriodType::Today => Some(AnalyticsPeriod::day(self.start - Duration::days(1))),
            PeriodType::ThisWeek => Some(AnalyticsPeriod::week(self.start - Duration::days(7))),
            PeriodType::LastWeek => Some(AnalyticsPeriod::week(self.start - Duration::days(14))),
            PeriodType::ThisMonth | PeriodType::LastMonth | PeriodType::CustomMonth => {
                let (year, month) = previous_month(self.start.year(), self.start.month());
                Some(AnalyticsPeriod::month_ym(year, month))
            }
            PeriodType::ThisYear => Some(AnalyticsPeriod::year(self.start.year() - 1)),
            PeriodType::LastYear => Some(AnalyticsPeriod::year(self.start.year() - 2)),
            PeriodType::CustomRange => {
                let days = (self.end_exclusive - self.start).num_days().max(1);
                let start = self.start - Duration::days(days);
                let end = self.start;
                Some(AnalyticsPeriod::new(
                    PeriodType::CustomRange,
                    start,
                    end,
                    format!("Poprzedni okres: {start} – {}", end - Duration::days(1)),
                    format!("custom:{start}:{}", end - Duration::days(1)),
                ))
            }
            PeriodType::All => None,
        }
    }

    pub fn previous_comparable(&self, today: NaiveDate) -> Option<AnalyticsPeriod> {
        let previous = self.previous()?;
        if !self.is_current() {
            return Some(previous);
        }
        let elapsed_days = ((today + Duration::days(1)) - self.start).num_days().max(1);
        let capped_end = previous.start + Duration::days(elapsed_days);
        if capped_end < previous.end_exclusive {
            return Some(AnalyticsPeriod::new(
                previous.kind,
                previous.start,
                capped_end,
                format!("{} (analogiczny fragment)", previous.label),
                format!("{}:partial", previous.key),
            ));
        }
        Some(previous)
    }

    pub fn resolve(option: Option<&str>, month: Option<i64>, year: Option<i64>) -> AnalyticsPeriod {
        let today = warsaw_today();
        if let Some(month_value) = month {
            let month = if (1..=12).contains(&month_value) {
                month_value as u32
            } else {
                today.month()
            };
            let year = match year {
                Some(value) => value.clamp(2000, today.year() as i64 + 1) as i32,
                None => today.year(),
            };
            return AnalyticsPeriod::month_ym(year, month);
        }
        let raw_option = option.unwrap_or("this_month").trim();
        if let Some(rest) = raw_option.strip_prefix("custom:") {
            let mut parts = rest.split(':');
            if let (Some(from), Some(to)) = (parts.next(), parts.next())
                && let (Some(start), Some(end_inclusive)) = (parse_date(from), parse_date(to))
                && end_inclusive >= start
            {
                let days = (end_inclusive - start).num_days();
                if days <= 3700 {
                    let end_exclusive = end_inclusive + Duration::days(1);
                    return AnalyticsPeriod::new(
                        PeriodType::CustomRange,
                        start,
                        end_exclusive,
                        format!("{start} – {end_inclusive}"),
                        format!("custom:{start}:{end_inclusive}"),
                    );
                }
            }
        }
        match raw_option {
            "today" => AnalyticsPeriod::day(today),
            "yesterday" => AnalyticsPeriod::day(today - Duration::days(1)),
            "last_7_days" => AnalyticsPeriod::new(
                PeriodType::CustomRange,
                today - Duration::days(6),
                today + Duration::days(1),
                "Ostatnie 7 dni".into(),
                "last_7_days".into(),
            ),
            "last_30_days" => AnalyticsPeriod::new(
                PeriodType::CustomRange,
                today - Duration::days(29),
                today + Duration::days(1),
                "Ostatnie 30 dni".into(),
                "last_30_days".into(),
            ),
            "last_90_days" => AnalyticsPeriod::new(
                PeriodType::CustomRange,
                today - Duration::days(89),
                today + Duration::days(1),
                "Ostatnie 90 dni".into(),
                "last_90_days".into(),
            ),
            "this_week" => AnalyticsPeriod::week(today),
            "last_week" => AnalyticsPeriod::week(today - Duration::days(7)),
            "last_month" => {
                let (year, month) = previous_month(today.year(), today.month());
                AnalyticsPeriod::month_ym(year, month)
            }
            "this_year" => AnalyticsPeriod::year(today.year()),
            "last_year" => AnalyticsPeriod::year(today.year() - 1),
            "all" => AnalyticsPeriod::new(
                PeriodType::All,
                NaiveDate::from_ymd_opt(2000, 1, 1).unwrap(),
                today + Duration::days(1),
                "Cały okres".into(),
                "all".into(),
            ),
            _ => AnalyticsPeriod::month_ym(today.year(), today.month()),
        }
    }

    /// Parsuje klucz okresu (np. `month:2026-10`, `week:2026-12-14`, `this_month`).
    pub fn from_key(key: &str) -> AnalyticsPeriod {
        let trimmed = key.trim();
        let trimmed = trimmed.strip_suffix(":partial").unwrap_or(trimmed);
        if let Some(rest) = trimmed.strip_prefix("month:")
            && let Some((year, month)) = parse_year_month(rest)
        {
            return AnalyticsPeriod::month_ym(year, month);
        }
        if let Some(rest) = trimmed.strip_prefix("year:")
            && let Ok(year) = rest.parse::<i32>()
        {
            return AnalyticsPeriod::year(year);
        }
        if let Some(rest) = trimmed.strip_prefix("week:")
            && let Some(date) = parse_date(rest)
        {
            return AnalyticsPeriod::week(date);
        }
        if let Some(rest) = trimmed.strip_prefix("day:")
            && let Some(date) = parse_date(rest)
        {
            return AnalyticsPeriod::day(date);
        }
        if let Some((year, month)) = parse_year_month(trimmed)
            && trimmed.len() == 7
        {
            return AnalyticsPeriod::month_ym(year, month);
        }
        AnalyticsPeriod::resolve(
            Some(if trimmed.is_empty() {
                "this_month"
            } else {
                trimmed
            }),
            None,
            None,
        )
    }

    pub fn day(date: NaiveDate) -> AnalyticsPeriod {
        AnalyticsPeriod::new(
            PeriodType::Today,
            date,
            date + Duration::days(1),
            format!("Dzisiaj · {date}"),
            format!("day:{date}"),
        )
    }

    pub fn week(any_date: NaiveDate) -> AnalyticsPeriod {
        let today_monday = monday_of(warsaw_today());
        let start = monday_of(any_date);
        let end = start + Duration::days(7);
        let kind = if start == today_monday {
            PeriodType::ThisWeek
        } else {
            PeriodType::LastWeek
        };
        let prefix = if kind == PeriodType::ThisWeek {
            "Ten tydzień"
        } else {
            "Tydzień"
        };
        AnalyticsPeriod::new(
            kind,
            start,
            end,
            format!("{prefix} · {start} – {}", end - Duration::days(1)),
            format!("week:{start}"),
        )
    }

    pub fn month_ym(year: i32, month: u32) -> AnalyticsPeriod {
        let month = month.clamp(1, 12);
        let today = warsaw_today();
        let start = month_start(year, month);
        let (next_year, next_month_value) = next_month(year, month);
        let end = month_start(next_year, next_month_value);
        let kind = if year == today.year() && month == today.month() {
            PeriodType::ThisMonth
        } else {
            PeriodType::CustomMonth
        };
        let label = format!("{} {}", MONTHS_PL[(month - 1) as usize], year);
        AnalyticsPeriod::new(
            kind,
            start,
            end,
            label,
            format!("month:{year:04}-{month:02}"),
        )
    }

    pub fn year(year: i32) -> AnalyticsPeriod {
        let today = warsaw_today();
        let start = NaiveDate::from_ymd_opt(year, 1, 1)
            .unwrap_or_else(|| NaiveDate::from_ymd_opt(2000, 1, 1).unwrap());
        let end =
            NaiveDate::from_ymd_opt(year + 1, 1, 1).unwrap_or_else(|| start + Duration::days(365));
        let kind = if year == today.year() {
            PeriodType::ThisYear
        } else {
            PeriodType::LastYear
        };
        AnalyticsPeriod::new(kind, start, end, year.to_string(), format!("year:{year}"))
    }
}

// ------------------------------------------------------------------ dane

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Totals {
    pub messages: i64,
    pub attachments: i64,
    pub reactions_given: i64,
    pub reactions_received: i64,
    pub voice_seconds: i64,
    pub voice_sessions: i64,
    pub longest_voice: i64,
    pub joins: i64,
    pub leaves: i64,
    pub text_xp: i64,
    pub voice_xp: i64,
    pub levels: i64,
    pub quizzes: i64,
    pub quiz_correct: i64,
    pub coin_flips: i64,
    pub coin_wins: i64,
    pub giveaways: i64,
    pub giveaway_joins: i64,
    pub poll_votes: i64,
    pub suggestions: i64,
    pub invites: i64,
    pub temp_voice: i64,
    pub active_days: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UserMonth {
    #[serde(flatten)]
    pub totals: Totals,
    pub text_channels: HashMap<String, i32>,
    pub voice_channels: HashMap<String, i64>,
    pub hours: Vec<i64>,
}

impl Default for UserMonth {
    fn default() -> Self {
        Self {
            totals: Totals::default(),
            text_channels: HashMap::new(),
            voice_channels: HashMap::new(),
            hours: vec![0; 24],
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnalyticsState {
    pub server_days: HashMap<String, HashMap<String, Totals>>,
    pub server_months: HashMap<String, HashMap<String, Totals>>,
    pub user_days: HashMap<String, HashMap<String, HashMap<String, Totals>>>,
    pub user_months: HashMap<String, HashMap<String, HashMap<String, UserMonth>>>,
    pub channel_days: HashMap<String, HashMap<String, HashMap<String, Totals>>>,
    pub channel_months: HashMap<String, HashMap<String, HashMap<String, Totals>>>,
    pub hours: HashMap<String, HashMap<String, Totals>>,
    pub published: HashMap<String, String>,
    pub opted_out: HashSet<String>,
    pub started_at: String,
    pub last_prune: i64,
}

// ------------------------------------------------------------------ snapshot

#[derive(Clone, Debug, Default)]
pub struct UserStat {
    pub id: String,
    pub messages: i64,
    pub voice_seconds: i64,
    pub attachments: i64,
    pub reactions_given: i64,
    pub reactions_received: i64,
    pub text_xp: i64,
    pub voice_xp: i64,
    pub levels: i64,
    pub quizzes: i64,
    pub quiz_correct: i64,
    pub coin_flips: i64,
    pub coin_wins: i64,
    pub giveaways: i64,
    pub giveaway_joins: i64,
    pub poll_votes: i64,
    pub suggestions: i64,
    pub invites: i64,
    pub voice_sessions: i64,
    pub longest_voice: i64,
    pub active_days: i32,
    pub rank: i32,
    pub top_text_channel: Option<String>,
    pub top_voice_channel: Option<String>,
    pub hours: Vec<i64>,
}

impl UserStat {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            hours: vec![0; 24],
            ..Default::default()
        }
    }

    pub fn total_xp(&self) -> i64 {
        self.text_xp + self.voice_xp
    }

    pub fn activity_score(&self) -> i64 {
        self.messages
            + self.voice_seconds / 60
            + self.total_xp() / 10
            + self.reactions_given
            + self.quizzes * 2
            + self.active_days as i64 * 5
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChannelStat {
    pub id: String,
    pub messages: i64,
    pub voice_seconds: i64,
}

#[derive(Clone, Debug)]
pub struct SnapshotPoint {
    pub date: NaiveDate,
    pub messages: i64,
    pub voice_seconds: i64,
}

#[derive(Clone, Debug, Default)]
pub struct AnalyticsSnapshot {
    pub guild_id: String,
    pub period: AnalyticsPeriod,
    pub tracking_start: String,
    pub messages: i64,
    pub voice_seconds: i64,
    pub attachments: i64,
    pub reactions_given: i64,
    pub reactions_received: i64,
    pub text_xp: i64,
    pub voice_xp: i64,
    pub levels: i64,
    pub quizzes: i64,
    pub quiz_correct: i64,
    pub coin_flips: i64,
    pub coin_wins: i64,
    pub giveaways: i64,
    pub giveaway_joins: i64,
    pub poll_votes: i64,
    pub suggestions: i64,
    pub invites: i64,
    pub temp_voice: i64,
    pub joins: i64,
    pub leaves: i64,
    pub active_users: i32,
    pub activity: Vec<SnapshotPoint>,
    pub daily_active: BTreeMap<String, i32>,
    pub hourly_messages: Vec<i64>,
    pub hourly_voice: Vec<i64>,
    pub users: Vec<UserStat>,
    pub text_channels: Vec<ChannelStat>,
    pub voice_channels: Vec<ChannelStat>,
    pub top_messages: Vec<UserStat>,
    pub top_voice: Vec<UserStat>,
    pub top_xp: Vec<UserStat>,
    pub top_active: Vec<UserStat>,
    pub target: UserStat,
}

impl Default for AnalyticsPeriod {
    fn default() -> Self {
        AnalyticsPeriod::resolve(Some("this_month"), None, None)
    }
}

impl AnalyticsSnapshot {
    pub fn new(guild_id: &str, period: AnalyticsPeriod, tracking_start: &str) -> Self {
        Self {
            guild_id: guild_id.to_string(),
            period,
            tracking_start: tracking_start.to_string(),
            hourly_messages: vec![0; 24],
            hourly_voice: vec![0; 24],
            target: UserStat::new(""),
            ..Self::default()
        }
    }

    pub fn total_xp(&self) -> i64 {
        self.text_xp + self.voice_xp
    }

    pub fn net_members(&self) -> i64 {
        self.joins - self.leaves
    }

    pub fn finish(&mut self) {
        self.users
            .sort_by_key(|a| std::cmp::Reverse(a.activity_score()));
        for (index, user) in self.users.iter_mut().enumerate() {
            user.rank = index as i32 + 1;
        }
        self.top_messages = top_users(&self.users, |u| u.messages, 10);
        self.top_voice = top_users(&self.users, |u| u.voice_seconds, 10);
        self.top_xp = top_users(&self.users, |u| u.total_xp(), 10);
        self.top_active = top_users(&self.users, |u| u.active_days as i64, 10);
        self.text_channels
            .sort_by_key(|a| std::cmp::Reverse(a.messages));
        self.voice_channels
            .sort_by_key(|a| std::cmp::Reverse(a.voice_seconds));
        self.activity.sort_by_key(|a| a.date);
    }

    pub fn to_json_value(
        &self,
        include_previous: bool,
        previous: Option<&AnalyticsSnapshot>,
    ) -> Value {
        let period = json!({
            "type": self.period.kind.name(),
            "start": self.period.start.to_string(),
            "endExclusive": self.period.end_exclusive.to_string(),
            "label": self.period.label,
            "key": self.period.key,
        });
        let totals = json!({
            "messages": self.messages,
            "voiceSeconds": self.voice_seconds,
            "attachments": self.attachments,
            "reactionsGiven": self.reactions_given,
            "reactionsReceived": self.reactions_received,
            "textXp": self.text_xp,
            "voiceXp": self.voice_xp,
            "xp": self.total_xp(),
            "totalXp": self.total_xp(),
            "levels": self.levels,
            "quizzes": self.quizzes,
            "quizCorrect": self.quiz_correct,
            "coinFlips": self.coin_flips,
            "coinWins": self.coin_wins,
            "giveaways": self.giveaways,
            "giveawayJoins": self.giveaway_joins,
            "pollVotes": self.poll_votes,
            "suggestions": self.suggestions,
            "invites": self.invites,
            "tempVoice": self.temp_voice,
            "joins": self.joins,
            "leaves": self.leaves,
            "netMembers": self.net_members(),
            "activeUsers": self.active_users,
        });
        let activity: Vec<Value> = self
            .activity
            .iter()
            .map(|point| {
                json!({
                    "date": point.date.to_string(),
                    "messages": point.messages,
                    "voiceSeconds": point.voice_seconds,
                    "voice": point.voice_seconds,
                })
            })
            .collect();
        let maps = |users: &[UserStat]| -> Vec<Value> { users.iter().map(user_json).collect() };
        let text_channels: Vec<Value> = self
            .text_channels
            .iter()
            .map(|channel| {
                json!({
                    "id": channel.id,
                    "messages": channel.messages,
                    "voiceSeconds": channel.voice_seconds,
                })
            })
            .collect();
        let voice_channels: Vec<Value> = self
            .voice_channels
            .iter()
            .map(|channel| {
                json!({
                    "id": channel.id,
                    "messages": channel.messages,
                    "voiceSeconds": channel.voice_seconds,
                })
            })
            .collect();
        let mut value = json!({
            "guildId": self.guild_id,
            "period": period,
            "periodType": self.period.kind.name(),
            "periodStart": self.period.start.to_string(),
            "periodEndExclusive": self.period.end_exclusive.to_string(),
            "periodLabel": self.period.label,
            "periodKey": self.period.key,
            "trackingStart": self.tracking_start,
            "messages": self.messages,
            "voiceSeconds": self.voice_seconds,
            "attachments": self.attachments,
            "reactionsGiven": self.reactions_given,
            "reactionsReceived": self.reactions_received,
            "textXp": self.text_xp,
            "voiceXp": self.voice_xp,
            "xp": self.total_xp(),
            "totalXp": self.total_xp(),
            "levels": self.levels,
            "quizzes": self.quizzes,
            "quizCorrect": self.quiz_correct,
            "coinFlips": self.coin_flips,
            "coinWins": self.coin_wins,
            "giveaways": self.giveaways,
            "giveawayJoins": self.giveaway_joins,
            "pollVotes": self.poll_votes,
            "suggestions": self.suggestions,
            "invites": self.invites,
            "tempVoice": self.temp_voice,
            "joins": self.joins,
            "leaves": self.leaves,
            "netMembers": self.net_members(),
            "activeUsers": self.active_users,
            "totals": totals,
            "activity": activity,
            "dailyActive": self.daily_active,
            "hourlyMessages": self.hourly_messages,
            "hourlyVoice": self.hourly_voice,
            "users": maps(&self.users),
            "textChannels": text_channels,
            "voiceChannels": voice_channels,
            "topMessages": maps(&self.top_messages),
            "topVoice": maps(&self.top_voice),
            "topXp": maps(&self.top_xp),
            "topActive": maps(&self.top_active),
            "target": user_json(&self.target),
        });
        if include_previous && let Some(obj) = value.as_object_mut() {
            match previous {
                Some(prev) => {
                    obj.insert("previous".into(), prev.to_json_value(false, None));
                }
                None => {
                    obj.insert("previous".into(), Value::Null);
                }
            }
        }
        value
    }
}

fn user_json(user: &UserStat) -> Value {
    let total_xp = user.total_xp();
    json!({
        "id": user.id,
        "messages": user.messages,
        "voiceSeconds": user.voice_seconds,
        "attachments": user.attachments,
        "reactionsGiven": user.reactions_given,
        "reactionsReceived": user.reactions_received,
        "textXp": user.text_xp,
        "voiceXp": user.voice_xp,
        "xp": total_xp,
        "totalXp": total_xp,
        "levels": user.levels,
        "quizzes": user.quizzes,
        "quizCorrect": user.quiz_correct,
        "coinFlips": user.coin_flips,
        "coinWins": user.coin_wins,
        "giveaways": user.giveaways,
        "giveawayJoins": user.giveaway_joins,
        "pollVotes": user.poll_votes,
        "suggestions": user.suggestions,
        "invites": user.invites,
        "voiceSessions": user.voice_sessions,
        "longestVoice": user.longest_voice,
        "activeDays": user.active_days,
        "rank": user.rank,
        "topTextChannel": user.top_text_channel,
        "topVoiceChannel": user.top_voice_channel,
        "hours": user.hours,
    })
}

fn top_users<F>(users: &[UserStat], metric: F, limit: usize) -> Vec<UserStat>
where
    F: Fn(&UserStat) -> i64,
{
    let mut items: Vec<&UserStat> = users.iter().collect();
    items.sort_by_key(|item| std::cmp::Reverse(metric(item)));
    items.into_iter().take(limit).cloned().collect()
}

fn add_totals(snapshot: &mut AnalyticsSnapshot, totals: &Totals) {
    snapshot.messages += totals.messages;
    snapshot.attachments += totals.attachments;
    snapshot.reactions_given += totals.reactions_given;
    snapshot.reactions_received += totals.reactions_received;
    snapshot.voice_seconds += totals.voice_seconds;
    snapshot.text_xp += totals.text_xp;
    snapshot.voice_xp += totals.voice_xp;
    snapshot.levels += totals.levels;
    snapshot.quizzes += totals.quizzes;
    snapshot.quiz_correct += totals.quiz_correct;
    snapshot.coin_flips += totals.coin_flips;
    snapshot.coin_wins += totals.coin_wins;
    snapshot.giveaways += totals.giveaways;
    snapshot.giveaway_joins += totals.giveaway_joins;
    snapshot.poll_votes += totals.poll_votes;
    snapshot.suggestions += totals.suggestions;
    snapshot.invites += totals.invites;
    snapshot.temp_voice += totals.temp_voice;
    snapshot.joins += totals.joins;
    snapshot.leaves += totals.leaves;
}

fn add_user_stat(stat: &mut UserStat, totals: &Totals, active_days: i32) {
    stat.messages += totals.messages;
    stat.voice_seconds += totals.voice_seconds;
    stat.attachments += totals.attachments;
    stat.reactions_given += totals.reactions_given;
    stat.reactions_received += totals.reactions_received;
    stat.text_xp += totals.text_xp;
    stat.voice_xp += totals.voice_xp;
    stat.levels += totals.levels;
    stat.quizzes += totals.quizzes;
    stat.quiz_correct += totals.quiz_correct;
    stat.coin_flips += totals.coin_flips;
    stat.coin_wins += totals.coin_wins;
    stat.giveaways += totals.giveaways;
    stat.giveaway_joins += totals.giveaway_joins;
    stat.poll_votes += totals.poll_votes;
    stat.suggestions += totals.suggestions;
    stat.invites += totals.invites;
    stat.voice_sessions += totals.voice_sessions;
    stat.longest_voice = stat.longest_voice.max(totals.longest_voice);
    stat.active_days += active_days;
}

fn add_hours(stat: &mut UserStat, hours: &[i64]) {
    if stat.hours.len() < 24 {
        stat.hours.resize(24, 0);
    }
    for (index, value) in hours.iter().take(24).enumerate() {
        stat.hours[index] += *value;
    }
}

fn is_active(stat: &Totals) -> bool {
    stat.messages > 0
        || stat.voice_seconds > 0
        || stat.text_xp > 0
        || stat.voice_xp > 0
        || stat.quizzes > 0
        || stat.coin_flips > 0
        || stat.reactions_given > 0
        || stat.reactions_received > 0
        || stat.suggestions > 0
        || stat.invites > 0
}

fn top_key(values: &HashMap<String, i32>) -> Option<String> {
    values
        .iter()
        .max_by_key(|(_, value)| **value)
        .map(|(key, _)| key.clone())
}

fn top_long_key(values: &HashMap<String, i64>) -> Option<String> {
    values
        .iter()
        .max_by_key(|(_, value)| **value)
        .map(|(key, _)| key.clone())
}

fn user_month_mut<'a>(
    state: &'a mut AnalyticsState,
    guild_id: &str,
    user_id: &str,
    date: NaiveDate,
) -> &'a mut UserMonth {
    let month_key = year_month_key(date);
    let month = state
        .user_months
        .entry(guild_id.to_string())
        .or_default()
        .entry(user_id.to_string())
        .or_default()
        .entry(month_key)
        .or_default();
    if month.hours.len() < 24 {
        month.hours.resize(24, 0);
    }
    month
}

fn apply_mutation(
    state: &mut AnalyticsState,
    guild_id: &str,
    user_id: Option<&str>,
    channel_id: Option<&str>,
    date: NaiveDate,
    hour: i32,
    mutation: &dyn Fn(&mut Totals),
) {
    let day_key = date.format("%Y-%m-%d").to_string();
    let month_key = year_month_key(date);
    let safe_hour = hour.clamp(0, 23) as usize;
    let hour_key = format!("{day_key}T{safe_hour:02}");

    let server_month = state
        .server_months
        .entry(guild_id.to_string())
        .or_default()
        .entry(month_key.clone())
        .or_default();
    let server_days = state.server_days.entry(guild_id.to_string()).or_default();
    let is_new_server_day = !server_days.contains_key(&day_key);
    let server_day = server_days.entry(day_key.clone()).or_default();
    if is_new_server_day {
        server_month.active_days += 1;
    }
    mutation(server_day);
    mutation(server_month);

    if let Some(user_id) = user_id {
        let user_month = state
            .user_months
            .entry(guild_id.to_string())
            .or_default()
            .entry(user_id.to_string())
            .or_default()
            .entry(month_key.clone())
            .or_default();
        if user_month.hours.len() < 24 {
            user_month.hours.resize(24, 0);
        }
        let user_days = state
            .user_days
            .entry(guild_id.to_string())
            .or_default()
            .entry(user_id.to_string())
            .or_default();
        let is_new_user_day = !user_days.contains_key(&day_key);
        let user_day = user_days.entry(day_key.clone()).or_default();
        if is_new_user_day {
            user_month.totals.active_days += 1;
        }
        mutation(user_day);
        mutation(&mut user_month.totals);
        user_month.hours[safe_hour] += 1;
    }

    if let Some(channel_id) = channel_id {
        let channel_days = state
            .channel_days
            .entry(guild_id.to_string())
            .or_default()
            .entry(channel_id.to_string())
            .or_default();
        let channel_day = channel_days.entry(day_key.clone()).or_default();
        mutation(channel_day);
        let channel_months = state
            .channel_months
            .entry(guild_id.to_string())
            .or_default()
            .entry(channel_id.to_string())
            .or_default();
        let channel_month = channel_months.entry(month_key.clone()).or_default();
        mutation(channel_month);
    }

    let hour_totals = state
        .hours
        .entry(guild_id.to_string())
        .or_default()
        .entry(hour_key)
        .or_default();
    mutation(hour_totals);
}

// ------------------------------------------------------------------ AnalyticsData

pub struct AnalyticsData {
    store: JsonData<AnalyticsState>,
}

fn current_settings() -> std::sync::Arc<crate::config::Settings> {
    crate::state::try_state()
        .map(|state| state.settings_shared())
        .unwrap_or_else(|| std::sync::Arc::new(crate::config::Settings::default()))
}

impl AnalyticsData {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: JsonData::new(data_dir.join("analytics.json")),
        }
    }

    pub fn load(&self) {
        self.store.load();
        let today = warsaw_today();
        self.store.write(|state| {
            if state.started_at.trim().is_empty() {
                state.started_at = today.format("%Y-%m-%d").to_string();
            }
            for users in state.user_months.values_mut() {
                for months in users.values_mut() {
                    for month in months.values_mut() {
                        if month.hours.len() < 24 {
                            month.hours.resize(24, 0);
                        }
                    }
                }
            }
        });
    }

    pub fn save(&self) {
        self.prune_if_needed();
        self.store.save();
    }

    pub fn read<R>(&self, f: impl FnOnce(&AnalyticsState) -> R) -> R {
        self.store.read(f)
    }

    pub fn tracking_start(&self) -> String {
        self.store.read(|state| state.started_at.clone())
    }

    pub fn published_message(&self, guild_id: &str, key: &str) -> Option<String> {
        self.store
            .read(|state| state.published.get(&format!("{guild_id}:{key}")).cloned())
    }

    pub fn mark_published(&self, guild_id: &str, key: &str, message_id: &str) {
        self.store.write(|state| {
            state
                .published
                .insert(format!("{guild_id}:{key}"), message_id.to_string());
        });
    }

    pub fn is_opted_out(&self, user_id: &str) -> bool {
        self.store.read(|state| state.opted_out.contains(user_id))
    }

    pub fn set_opted_out(&self, user_id: &str, opted_out: bool) {
        self.store.write(|state| {
            if opted_out {
                state.opted_out.insert(user_id.to_string());
            } else {
                state.opted_out.remove(user_id);
            }
        });
    }

    pub fn delete_user(&self, guild_id: &str, user_id: &str) {
        self.store.write(|state| {
            if let Some(days) = state.user_days.get_mut(guild_id) {
                days.remove(user_id);
            }
            if let Some(months) = state.user_months.get_mut(guild_id) {
                months.remove(user_id);
            }
        });
    }

    // ---------------------------------------------------------------- zapis zdarzen (nowe API)

    pub fn message_at(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: &str,
        attachments: i64,
        date: NaiveDate,
        hour: i32,
    ) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                Some(channel_id),
                date,
                hour,
                &|totals| {
                    totals.messages += 1;
                    totals.attachments += attachments;
                },
            );
            let month = user_month_mut(state, guild_id, user_id, date);
            *month
                .text_channels
                .entry(channel_id.to_string())
                .or_insert(0) += 1;
        });
    }

    pub fn voice_seconds_at(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: &str,
        seconds: i64,
        date: NaiveDate,
        hour: i32,
    ) {
        if seconds <= 0 {
            return;
        }
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                Some(channel_id),
                date,
                hour,
                &|totals| {
                    totals.voice_seconds += seconds;
                },
            );
            let month = user_month_mut(state, guild_id, user_id, date);
            *month
                .voice_channels
                .entry(channel_id.to_string())
                .or_insert(0) += seconds;
        });
    }

    pub fn voice_session_at(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: &str,
        duration: i64,
        date: NaiveDate,
        hour: i32,
    ) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                Some(channel_id),
                date,
                hour,
                &|totals| {
                    totals.voice_sessions += 1;
                    totals.longest_voice = totals.longest_voice.max(duration);
                },
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xp_at(
        &self,
        guild_id: &str,
        user_id: &str,
        date: NaiveDate,
        hour: i32,
        text_xp: i64,
        voice_xp: i64,
        levels: i64,
    ) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| {
                    totals.text_xp += text_xp;
                    totals.voice_xp += voice_xp;
                    totals.levels += levels;
                },
            );
        });
    }

    pub fn reaction_at(
        &self,
        guild_id: &str,
        user_id: &str,
        received_user_id: Option<&str>,
        date: NaiveDate,
        hour: i32,
    ) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| {
                    totals.reactions_given += 1;
                },
            );
            if let Some(received) = received_user_id {
                apply_mutation(
                    state,
                    guild_id,
                    Some(received),
                    None,
                    date,
                    hour,
                    &|totals| {
                        totals.reactions_received += 1;
                    },
                );
            }
        });
    }

    pub fn join_at(&self, guild_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(state, guild_id, None, None, date, hour, &|totals| {
                totals.joins += 1
            });
        });
    }

    pub fn leave_at(&self, guild_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(state, guild_id, None, None, date, hour, &|totals| {
                totals.leaves += 1
            });
        });
    }

    pub fn quiz_at(
        &self,
        guild_id: &str,
        user_id: &str,
        correct: bool,
        date: NaiveDate,
        hour: i32,
    ) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| {
                    totals.quizzes += 1;
                    if correct {
                        totals.quiz_correct += 1;
                    }
                },
            );
        });
    }

    pub fn coinflip_at(
        &self,
        guild_id: &str,
        user_id: &str,
        flips: i64,
        wins: i64,
        date: NaiveDate,
        hour: i32,
    ) {
        if flips <= 0 {
            return;
        }
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| {
                    totals.coin_flips += flips;
                    totals.coin_wins += wins.max(0);
                },
            );
        });
    }

    pub fn giveaway_started_at(&self, guild_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(state, guild_id, None, None, date, hour, &|totals| {
                totals.giveaways += 1
            });
        });
    }

    pub fn giveaway_join_at(&self, guild_id: &str, user_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| {
                    totals.giveaway_joins += 1;
                },
            );
        });
    }

    pub fn poll_vote_at(&self, guild_id: &str, user_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| totals.poll_votes += 1,
            );
        });
    }

    pub fn suggestion_at(&self, guild_id: &str, user_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| totals.suggestions += 1,
            );
        });
    }

    pub fn invite_at(&self, guild_id: &str, user_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(
                state,
                guild_id,
                Some(user_id),
                None,
                date,
                hour,
                &|totals| totals.invites += 1,
            );
        });
    }

    pub fn temp_voice_at(&self, guild_id: &str, date: NaiveDate, hour: i32) {
        self.store.write(|state| {
            apply_mutation(state, guild_id, None, None, date, hour, &|totals| {
                totals.temp_voice += 1
            });
        });
    }

    // ---------------------------------------------------------------- stare API (zachowane dla kompatybilnosci)

    pub fn message(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: &str,
        attachments: i64,
        day: &str,
        hour: usize,
    ) {
        let date = parse_date_or_today(day);
        self.message_at(
            guild_id,
            user_id,
            channel_id,
            attachments,
            date,
            hour as i32,
        );
    }

    pub fn voice_session(
        &self,
        guild_id: &str,
        user_id: &str,
        channel_id: &str,
        seconds: i64,
        day: &str,
        hour: usize,
    ) {
        if seconds <= 0 {
            return;
        }
        let date = parse_date_or_today(day);
        let hour = hour as i32;
        self.voice_seconds_at(guild_id, user_id, channel_id, seconds, date, hour);
        self.voice_session_at(guild_id, user_id, channel_id, seconds, date, hour);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn xp(
        &self,
        guild_id: &str,
        user_id: &str,
        text: i64,
        voice: i64,
        level_ups: i64,
        day: &str,
        hour: usize,
    ) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_leveling {
            return;
        }
        let date = parse_date_or_today(day);
        let hour = hour as i32;
        if text > 0 {
            self.xp_at(guild_id, user_id, date, hour, text, 0, level_ups);
        }
        if voice > 0 {
            self.xp_at(guild_id, user_id, date, hour, 0, voice, level_ups);
        }
    }

    pub fn reaction(&self, guild_id: &str, user_id: &str, received_user_id: &str) {
        let now = warsaw_now();
        let received = if received_user_id.trim().is_empty() {
            None
        } else {
            Some(received_user_id)
        };
        self.reaction_at(
            guild_id,
            user_id,
            received,
            now.date_naive(),
            now.hour() as i32,
        );
    }

    pub fn join(&self, guild_id: &str, day: &str, hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_joins {
            return;
        }
        self.join_at(guild_id, parse_date_or_today(day), hour as i32);
    }

    pub fn leave(&self, guild_id: &str, day: &str, hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_leaves {
            return;
        }
        self.leave_at(guild_id, parse_date_or_today(day), hour as i32);
    }

    pub fn quiz(&self, guild_id: &str, user_id: &str, correct: bool, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_entertainment {
            return;
        }
        let now = warsaw_now();
        self.quiz_at(
            guild_id,
            user_id,
            correct,
            now.date_naive(),
            now.hour() as i32,
        );
    }

    pub fn coinflip(
        &self,
        guild_id: &str,
        user_id: &str,
        flips: i64,
        wins: i64,
        _day: &str,
        _hour: usize,
    ) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_entertainment {
            return;
        }
        let now = warsaw_now();
        self.coinflip_at(
            guild_id,
            user_id,
            flips,
            wins,
            now.date_naive(),
            now.hour() as i32,
        );
    }

    pub fn giveaway_started(&self, guild_id: &str, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_entertainment {
            return;
        }
        let now = warsaw_now();
        self.giveaway_started_at(guild_id, now.date_naive(), now.hour() as i32);
    }

    pub fn giveaway_join(&self, guild_id: &str, user_id: &str, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_entertainment {
            return;
        }
        let now = warsaw_now();
        self.giveaway_join_at(guild_id, user_id, now.date_naive(), now.hour() as i32);
    }

    pub fn poll_vote(&self, guild_id: &str, user_id: &str, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_entertainment {
            return;
        }
        let now = warsaw_now();
        self.poll_vote_at(guild_id, user_id, now.date_naive(), now.hour() as i32);
    }

    pub fn suggestion(&self, guild_id: &str, user_id: &str, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled || !settings.wrapped_track_entertainment {
            return;
        }
        let now = warsaw_now();
        self.suggestion_at(guild_id, user_id, now.date_naive(), now.hour() as i32);
    }

    pub fn invite(&self, guild_id: &str, user_id: &str, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled {
            return;
        }
        let now = warsaw_now();
        self.invite_at(guild_id, user_id, now.date_naive(), now.hour() as i32);
    }

    pub fn temp_voice(&self, guild_id: &str, _day: &str, _hour: usize) {
        let settings = current_settings();
        if !settings.wrapped_enabled {
            return;
        }
        let now = warsaw_now();
        self.temp_voice_at(guild_id, now.date_naive(), now.hour() as i32);
    }

    // ---------------------------------------------------------------- agregacja

    pub fn aggregate(
        &self,
        guild_id: &str,
        period: &AnalyticsPeriod,
        target_user_id: Option<&str>,
    ) -> AnalyticsSnapshot {
        let target_id = target_user_id.unwrap_or("");
        self.store.read(|state| {
            let tracking_start = if state.started_at.trim().is_empty() {
                warsaw_today().format("%Y-%m-%d").to_string()
            } else {
                state.started_at.clone()
            };
            let mut snapshot = AnalyticsSnapshot::new(guild_id, period.clone(), &tracking_start);
            let monthly = period.uses_monthly();

            if monthly {
                if let Some(server) = state.server_months.get(guild_id) {
                    for (key, totals) in server {
                        if period.contains_month(key) {
                            add_totals(&mut snapshot, totals);
                        }
                    }
                }
            } else if let Some(server) = state.server_days.get(guild_id) {
                for (key, totals) in server {
                    if let Some(date) = parse_date(key)
                        && period.contains(date)
                    {
                        add_totals(&mut snapshot, totals);
                    }
                }
            }

            let user_months = state.user_months.get(guild_id);
            if monthly {
                if let Some(users) = user_months {
                    for (user_id, months) in users {
                        let mut stat = UserStat::new(user_id.clone());
                        let mut channel_text: HashMap<String, i32> = HashMap::new();
                        let mut channel_voice: HashMap<String, i64> = HashMap::new();
                        for (month_key, month) in months {
                            if !period.contains_month(month_key) {
                                continue;
                            }
                            add_user_stat(&mut stat, &month.totals, month.totals.active_days);
                            add_hours(&mut stat, &month.hours);
                            for (id, count) in &month.text_channels {
                                *channel_text.entry(id.clone()).or_insert(0) += *count;
                            }
                            for (id, seconds) in &month.voice_channels {
                                *channel_voice.entry(id.clone()).or_insert(0) += *seconds;
                            }
                        }
                        if stat.messages > 0
                            || stat.voice_seconds > 0
                            || stat.text_xp > 0
                            || stat.voice_xp > 0
                            || stat.quizzes > 0
                            || stat.coin_flips > 0
                            || stat.reactions_given > 0
                            || stat.reactions_received > 0
                            || stat.suggestions > 0
                            || stat.invites > 0
                        {
                            stat.top_text_channel = top_key(&channel_text);
                            stat.top_voice_channel = top_long_key(&channel_voice);
                            snapshot.users.push(stat);
                        }
                    }
                }
            } else if let Some(users) = state.user_days.get(guild_id) {
                for (user_id, days) in users {
                    let mut stat = UserStat::new(user_id.clone());
                    let mut active_days = 0i32;
                    for (day_key, totals) in days {
                        let Some(date) = parse_date(day_key) else {
                            continue;
                        };
                        if !period.contains(date) {
                            continue;
                        }
                        add_user_stat(&mut stat, totals, 0);
                        active_days += 1;
                    }
                    if active_days > 0 {
                        stat.active_days = active_days;
                        if let Some(month_map) = user_months.and_then(|users| users.get(user_id)) {
                            let mut channel_text: HashMap<String, i32> = HashMap::new();
                            let mut channel_voice: HashMap<String, i64> = HashMap::new();
                            for (month_key, month) in month_map {
                                if !period.contains_month(month_key) {
                                    continue;
                                }
                                for (id, count) in &month.text_channels {
                                    *channel_text.entry(id.clone()).or_insert(0) += *count;
                                }
                                for (id, seconds) in &month.voice_channels {
                                    *channel_voice.entry(id.clone()).or_insert(0) += *seconds;
                                }
                                add_hours(&mut stat, &month.hours);
                            }
                            stat.top_text_channel = top_key(&channel_text);
                            stat.top_voice_channel = top_long_key(&channel_voice);
                        }
                        snapshot.users.push(stat);
                    }
                }
            }
            snapshot.active_users = snapshot.users.len() as i32;

            let channels = if monthly {
                state.channel_months.get(guild_id)
            } else {
                state.channel_days.get(guild_id)
            };
            if let Some(channels) = channels {
                for (channel_id, buckets) in channels {
                    let mut stat = ChannelStat {
                        id: channel_id.clone(),
                        ..Default::default()
                    };
                    for (key, totals) in buckets {
                        let included = if monthly {
                            period.contains_month(key)
                        } else {
                            parse_date(key).is_some_and(|date| period.contains(date))
                        };
                        if included {
                            stat.messages += totals.messages;
                            stat.voice_seconds += totals.voice_seconds;
                        }
                    }
                    if stat.messages > 0 || stat.voice_seconds > 0 {
                        if stat.voice_seconds > 0 {
                            snapshot.voice_channels.push(ChannelStat {
                                id: stat.id.clone(),
                                messages: stat.messages,
                                voice_seconds: stat.voice_seconds,
                            });
                        }
                        if stat.messages > 0 {
                            snapshot.text_channels.push(stat);
                        }
                    }
                }
            }

            if let Some(activity_days) = state.server_days.get(guild_id) {
                for (key, totals) in activity_days {
                    if let Some(date) = parse_date(key)
                        && period.contains(date)
                    {
                        snapshot.activity.push(SnapshotPoint {
                            date,
                            messages: totals.messages,
                            voice_seconds: totals.voice_seconds,
                        });
                    }
                }
            }
            if snapshot.activity.is_empty()
                && monthly
                && let Some(server_months) = state.server_months.get(guild_id)
            {
                for (key, totals) in server_months {
                    if period.contains_month(key)
                        && let Some((year, month)) = parse_year_month(key)
                    {
                        snapshot.activity.push(SnapshotPoint {
                            date: month_start(year, month),
                            messages: totals.messages,
                            voice_seconds: totals.voice_seconds,
                        });
                    }
                }
            }

            let mut active_days: BTreeMap<String, i32> = BTreeMap::new();
            if let Some(user_days) = state.user_days.get(guild_id) {
                for days in user_days.values() {
                    for (day_key, totals) in days {
                        let Some(date) = parse_date(day_key) else {
                            continue;
                        };
                        if !period.contains(date) || !is_active(totals) {
                            continue;
                        }
                        *active_days.entry(day_key.clone()).or_insert(0) += 1;
                    }
                }
            }
            snapshot.daily_active = active_days;

            if let Some(hours) = state.hours.get(guild_id) {
                for (key, totals) in hours {
                    if key.len() < 13 {
                        continue;
                    }
                    let Some(date) = key.get(0..10).and_then(parse_date) else {
                        continue;
                    };
                    if !period.contains(date) {
                        continue;
                    }
                    let Some(hour) = key
                        .get(11..13)
                        .and_then(|value| value.parse::<usize>().ok())
                    else {
                        continue;
                    };
                    if hour < 24 {
                        snapshot.hourly_messages[hour] += totals.messages;
                        snapshot.hourly_voice[hour] += totals.voice_seconds;
                    }
                }
            }

            snapshot.target = snapshot
                .users
                .iter()
                .find(|user| user.id == target_id)
                .cloned()
                .unwrap_or_else(|| UserStat::new(target_id));
            snapshot.finish();
            snapshot
        })
    }

    pub fn aggregate_with_previous(
        &self,
        guild_id: &str,
        period: &AnalyticsPeriod,
        target_user_id: Option<&str>,
    ) -> (AnalyticsSnapshot, Option<AnalyticsSnapshot>) {
        let snapshot = self.aggregate(guild_id, period, target_user_id);
        let previous = period
            .previous_comparable(warsaw_today())
            .map(|previous_period| self.aggregate(guild_id, &previous_period, target_user_id));
        (snapshot, previous)
    }

    pub fn snapshot_for(&self, guild_id: &str, period_key: &str, target_id: &str) -> Value {
        let period = AnalyticsPeriod::from_key(period_key);
        let target = if target_id.trim().is_empty() {
            None
        } else {
            Some(target_id)
        };
        let (snapshot, previous) = self.aggregate_with_previous(guild_id, &period, target);
        snapshot.to_json_value(true, previous.as_ref())
    }

    pub fn snapshot(&self, guild_id: &str, period_key: &str) -> Value {
        self.snapshot_for(guild_id, period_key, "")
    }

    // ---------------------------------------------------------------- retencja

    fn prune_if_needed(&self) {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        let should_prune = self
            .store
            .read(|state| now_ms - state.last_prune >= 3_600_000);
        if !should_prune {
            return;
        }
        let settings = current_settings();
        let daily_retention = (settings.wrapped_daily_retention as i64).max(30);
        let hourly_retention = (settings.wrapped_hourly_retention as i64).max(7);
        let today = warsaw_today();
        let daily_cutoff = today - Duration::days(daily_retention);
        let hourly_cutoff = today - Duration::days(hourly_retention);
        self.store.write(|state| {
            state.last_prune = now_ms;
            for map in state.server_days.values_mut() {
                map.retain(|key, _| {
                    parse_date(key)
                        .map(|date| date >= daily_cutoff)
                        .unwrap_or(false)
                });
            }
            for users in state.user_days.values_mut() {
                for map in users.values_mut() {
                    map.retain(|key, _| {
                        parse_date(key)
                            .map(|date| date >= daily_cutoff)
                            .unwrap_or(false)
                    });
                }
            }
            for channels in state.channel_days.values_mut() {
                for map in channels.values_mut() {
                    map.retain(|key, _| {
                        parse_date(key)
                            .map(|date| date >= daily_cutoff)
                            .unwrap_or(false)
                    });
                }
            }
            for map in state.hours.values_mut() {
                map.retain(|key, _| {
                    key.get(0..10)
                        .and_then(parse_date)
                        .map(|date| date >= hourly_cutoff)
                        .unwrap_or(false)
                });
            }
        });
    }
}
