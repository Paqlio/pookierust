use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

use super::json::JsonData;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    week_start: Option<String>,
    last_winner: Option<String>,
    xp: BTreeMap<String, i64>,
}

pub struct WeeklyRanking {
    store: JsonData<Stored>,
    state: Mutex<WeeklyState>,
}

struct WeeklyState {
    week_start: NaiveDate,
    last_winner: Option<String>,
    xp: BTreeMap<String, i64>,
    dirty: bool,
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    let days = date.weekday().num_days_from_monday() as i64;
    date - Duration::days(days)
}

impl WeeklyRanking {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: JsonData::new(data_dir.join("weekly.json")),
            state: Mutex::new(WeeklyState {
                week_start: monday_of(Local::now().date_naive()),
                last_winner: None,
                xp: BTreeMap::new(),
                dirty: false,
            }),
        }
    }

    pub fn load(&self) {
        self.store.load();
        let current_week = monday_of(Local::now().date_naive());
        let stored = self.store.read(|s| s.clone());
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(start) = stored
            .week_start
            .as_deref()
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        {
            state.week_start = start;
            if start != current_week {
                state.week_start = current_week;
                state.xp.clear();
                state.last_winner = stored.last_winner;
            } else {
                state.last_winner = stored.last_winner;
                state.xp = stored.xp.into_iter().filter(|(_, v)| *v > 0).collect();
            }
        } else {
            state.week_start = current_week;
        }
        state.dirty = false;
    }

    pub fn save(&self) {
        let snapshot = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !state.dirty {
                return;
            }
            state.dirty = false;
            Stored {
                week_start: Some(state.week_start.format("%Y-%m-%d").to_string()),
                last_winner: state.last_winner.clone(),
                xp: state.xp.clone(),
            }
        };
        self.store.write(|s| *s = snapshot);
        if !self.store.save() {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.dirty = true;
        }
    }

    pub fn reset_week(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.xp.clear();
        state.week_start = monday_of(Local::now().date_naive());
        state.dirty = true;
        drop(state);
        self.save();
    }

    pub fn add_xp(&self, user_id: &str, amount: i64) {
        if amount <= 0 {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = state.xp.entry(user_id.to_string()).or_insert(0);
        *entry = entry.saturating_add(amount);
        state.dirty = true;
        drop(state);
    }

    pub fn xp_for(&self, user_id: &str) -> i64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .xp
            .get(user_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn rank_for(&self, user_id: &str) -> usize {
        self.sorted()
            .iter()
            .position(|(id, _)| id == user_id)
            .map(|i| i + 1)
            .unwrap_or(0)
    }

    pub fn set_xp(&self, user_id: &str, value: i64) {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if value <= 0 {
                state.xp.remove(user_id);
            } else {
                state.xp.insert(user_id.to_string(), value);
            }
            state.dirty = true;
        }
        self.save();
    }

    pub fn adjust_xp(&self, user_id: &str, delta: i64) {
        let current = self.xp_for(user_id);
        self.set_xp(user_id, (current + delta).max(0));
    }

    pub fn sorted(&self) -> Vec<(String, i64)> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut entries: Vec<(String, i64)> =
            state.xp.iter().map(|(k, v)| (k.clone(), *v)).collect();
        drop(state);
        entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        entries
    }

    pub fn week_start(&self) -> String {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .week_start
            .format("%Y-%m-%d")
            .to_string()
    }

    pub fn week_end(&self) -> String {
        let start = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .week_start;
        (start + Duration::days(6)).format("%Y-%m-%d").to_string()
    }

    pub fn week_start_date(&self) -> NaiveDate {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .week_start
    }

    pub fn last_winner(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_winner
            .clone()
    }

    pub fn finalize_week(&self) -> (Option<String>, i64) {
        let sorted = self.sorted();
        let winner = sorted.first().cloned();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.last_winner = winner.as_ref().map(|(id, _)| id.clone());
        state.xp.clear();
        state.week_start = monday_of(Local::now().date_naive());
        state.dirty = true;
        drop(state);
        self.save();
        (
            winner.as_ref().map(|(id, _)| id.clone()),
            winner.map(|(_, xp)| xp).unwrap_or(0),
        )
    }
}

#[allow(dead_code)]
fn _weekday_type(_: Weekday) {}
