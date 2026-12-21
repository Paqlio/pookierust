use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, Utc};
use chrono_tz::Europe::Warsaw;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::json::JsonData;

pub const MAX_EVENTS_PER_GUILD: usize = 3000;
pub const JOIN: &str = "join";
pub const LEAVE: &str = "leave";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemberEvent {
    pub id: i64,
    pub user_id: String,
    pub name: String,
    pub avatar: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub at: i64,
    pub account_created_at: i64,
    pub joined_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemberEventState {
    pub guilds: HashMap<String, Vec<MemberEvent>>,
    pub sequence: i64,
    pub started_at: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberSummary {
    pub joins24h: i64,
    pub leaves24h: i64,
    pub joins7d: i64,
    pub leaves7d: i64,
    pub joins30d: i64,
    pub leaves30d: i64,
    pub joins_total: i64,
    pub leaves_total: i64,
    pub tracked: i64,
    pub last_event_at: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyPoint {
    pub date: String,
    pub joins: i64,
    pub leaves: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberInsights {
    pub avg_tenure_seconds: i64,
    pub longest_tenure_seconds: i64,
    pub returning_members: i64,
    pub new_account_joins: i64,
    pub cohort7d: i64,
    pub retention7d: i64,
    pub cohort30d: i64,
    pub retention30d: i64,
    pub tracking_days: i64,
    pub daily: Vec<DailyPoint>,
}

pub struct MemberEventData {
    store: JsonData<MemberEventState>,
}

fn warsaw_date(timestamp: i64) -> chrono::NaiveDate {
    DateTime::from_timestamp(timestamp, 0)
        .map(|dt| dt.with_timezone(&Warsaw).date_naive())
        .unwrap_or_else(|| Utc::now().with_timezone(&Warsaw).date_naive())
}

fn cohort(
    events: &[MemberEvent],
    leaves: &HashMap<String, Vec<i64>>,
    from: i64,
    to: i64,
    window: i64,
    now: i64,
) -> (i64, i64) {
    let mut total = 0i64;
    let mut retained = 0i64;
    for event in events {
        if event.kind != JOIN || event.at < from || event.at >= to {
            continue;
        }
        total += 1;
        if !left_within(leaves.get(&event.user_id), event.at, window, now) {
            retained += 1;
        }
    }
    let retention = if total == 0 {
        -1
    } else {
        // Java: Math.round(retained * 100.0 / total)
        ((retained as f64 * 100.0 / total as f64) + 0.5).floor() as i64
    };
    (total, retention)
}

fn left_within(times: Option<&Vec<i64>>, after: i64, window: i64, now: i64) -> bool {
    let Some(times) = times else {
        return false;
    };
    if times.is_empty() {
        return false;
    }
    let end = now.min(after.saturating_add(window));
    let (mut low, mut high) = (0usize, times.len());
    while low < high {
        let mid = (low + high) / 2;
        if times[mid] < after {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low < times.len() && times[low] < end
}

impl MemberEventData {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: JsonData::new(data_dir.join("member-events.json")),
        }
    }

    pub fn load(&self) {
        self.store.load();
        self.store.write(|state| {
            if state.started_at.trim().is_empty() {
                state.started_at = Utc::now().to_rfc3339();
            }
            for events in state.guilds.values_mut() {
                events.retain(|event| !event.user_id.is_empty());
                events.truncate(MAX_EVENTS_PER_GUILD);
            }
        });
    }

    pub fn save(&self) {
        self.store.save();
    }

    pub fn tracking_start(&self) -> String {
        self.store.read(|state| state.started_at.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        guild_id: &str,
        kind: &str,
        user_id: &str,
        name: &str,
        avatar: &str,
        at: i64,
        account_created_at: i64,
        joined_at: i64,
    ) {
        if guild_id.trim().is_empty() || user_id.trim().is_empty() {
            return;
        }
        self.store.write(|state| {
            state.sequence += 1;
            let event = MemberEvent {
                id: state.sequence,
                user_id: user_id.to_string(),
                name: if name.trim().is_empty() {
                    user_id.to_string()
                } else {
                    name.to_string()
                },
                avatar: avatar.to_string(),
                kind: if kind == LEAVE { LEAVE } else { JOIN }.to_string(),
                at,
                account_created_at,
                joined_at,
            };
            let events = state.guilds.entry(guild_id.to_string()).or_default();
            events.insert(0, event);
            events.truncate(MAX_EVENTS_PER_GUILD);
        });
    }

    pub fn summary(&self, guild_id: &str) -> MemberSummary {
        let now = Utc::now().timestamp();
        let day = 24 * 60 * 60;
        self.store.read(|state| {
            let mut summary = MemberSummary::default();
            let Some(events) = state.guilds.get(guild_id) else {
                return summary;
            };
            let day_cutoff = now - day;
            let week_cutoff = now - 7 * day;
            let month_cutoff = now - 30 * day;
            for event in events {
                let join = event.kind == JOIN;
                if join {
                    summary.joins_total += 1;
                } else {
                    summary.leaves_total += 1;
                }
                if event.at >= day_cutoff {
                    if join {
                        summary.joins24h += 1;
                    } else {
                        summary.leaves24h += 1;
                    }
                }
                if event.at >= week_cutoff {
                    if join {
                        summary.joins7d += 1;
                    } else {
                        summary.leaves7d += 1;
                    }
                }
                if event.at >= month_cutoff {
                    if join {
                        summary.joins30d += 1;
                    } else {
                        summary.leaves30d += 1;
                    }
                }
                summary.last_event_at = summary.last_event_at.max(event.at);
            }
            summary.tracked = events.len() as i64;
            summary
        })
    }

    pub fn insights_struct(&self, guild_id: &str) -> MemberInsights {
        let mut insights = MemberInsights::default();
        let now = Utc::now().timestamp();
        let day = 24i64 * 60 * 60;
        let today = warsaw_date(now);
        self.store.read(|state| {
            let Some(events) = state.guilds.get(guild_id) else {
                return;
            };
            let mut daily: BTreeMap<chrono::NaiveDate, [i64; 2]> = BTreeMap::new();
            for index in (0..14).rev() {
                daily.insert(today - Duration::days(index), [0, 0]);
            }
            let mut joins_per_user: HashMap<String, i64> = HashMap::new();
            let mut leaves_per_user: HashMap<String, Vec<i64>> = HashMap::new();
            let mut tenure_sum = 0i64;
            let mut tenure_count = 0i64;
            for event in events {
                let join = event.kind == JOIN;
                if join {
                    *joins_per_user.entry(event.user_id.clone()).or_insert(0) += 1;
                    if event.at >= now - 30 * day
                        && event.account_created_at > 0
                        && event.at - event.account_created_at <= 7 * day
                    {
                        insights.new_account_joins += 1;
                    }
                } else {
                    leaves_per_user
                        .entry(event.user_id.clone())
                        .or_default()
                        .push(event.at);
                    if event.joined_at > 0 {
                        let tenure = (event.at - event.joined_at).max(0);
                        tenure_sum += tenure;
                        tenure_count += 1;
                        insights.longest_tenure_seconds =
                            insights.longest_tenure_seconds.max(tenure);
                    }
                }
                let date = warsaw_date(event.at);
                if let Some(bucket) = daily.get_mut(&date) {
                    bucket[if join { 0 } else { 1 }] += 1;
                }
            }
            for (date, bucket) in daily {
                insights.daily.push(DailyPoint {
                    date: date.to_string(),
                    joins: bucket[0],
                    leaves: bucket[1],
                });
            }
            insights.avg_tenure_seconds = if tenure_count == 0 {
                0
            } else {
                tenure_sum / tenure_count
            };
            insights.returning_members =
                joins_per_user.values().filter(|count| **count > 1).count() as i64;
            for times in leaves_per_user.values_mut() {
                times.sort_unstable();
            }
            let week = cohort(
                events,
                &leaves_per_user,
                now - 14 * day,
                now - 7 * day,
                7 * day,
                now,
            );
            insights.cohort7d = week.0;
            insights.retention7d = week.1;
            let month = cohort(
                events,
                &leaves_per_user,
                now - 60 * day,
                now - 30 * day,
                30 * day,
                now,
            );
            insights.cohort30d = month.0;
            insights.retention30d = month.1;
            if !state.started_at.trim().is_empty()
                && let Ok(started) = DateTime::parse_from_rfc3339(&state.started_at)
            {
                let started_secs = started.timestamp();
                insights.tracking_days = ((now - started_secs) / day).max(0);
            }
        });
        insights
    }

    pub fn insights(&self, guild_id: &str) -> BTreeMap<String, serde_json::Value> {
        let insights = self.insights_struct(guild_id);
        let mut map = BTreeMap::new();
        map.insert(
            "avgTenureSeconds".into(),
            serde_json::json!(insights.avg_tenure_seconds),
        );
        map.insert(
            "longestTenureSeconds".into(),
            serde_json::json!(insights.longest_tenure_seconds),
        );
        map.insert(
            "returningMembers".into(),
            serde_json::json!(insights.returning_members),
        );
        map.insert(
            "newAccountJoins".into(),
            serde_json::json!(insights.new_account_joins),
        );
        map.insert("cohort7d".into(), serde_json::json!(insights.cohort7d));
        map.insert(
            "retention7d".into(),
            serde_json::json!(insights.retention7d),
        );
        map.insert("cohort30d".into(), serde_json::json!(insights.cohort30d));
        map.insert(
            "retention30d".into(),
            serde_json::json!(insights.retention30d),
        );
        map.insert(
            "trackingDays".into(),
            serde_json::json!(insights.tracking_days),
        );
        map.insert(
            "daily".into(),
            serde_json::to_value(&insights.daily).unwrap_or_default(),
        );
        map
    }

    pub fn events(&self, guild_id: &str, kind: &str, query: &str) -> Vec<MemberEvent> {
        let wanted = kind.trim().to_lowercase();
        let search = query.trim().to_lowercase();
        self.store.read(|state| {
            state
                .guilds
                .get(guild_id)
                .map(|events| {
                    events
                        .iter()
                        .filter(|event| {
                            ((wanted != JOIN && wanted != LEAVE) || wanted == event.kind)
                                && (search.is_empty()
                                    || event.name.to_lowercase().contains(&search)
                                    || event.user_id.contains(&search))
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        })
    }
}
