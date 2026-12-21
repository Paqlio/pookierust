use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::json::JsonData;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub text: String,
    pub category: String,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: i64,
    pub order: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QuestionSettings {
    pub enabled: bool,
    pub channel_id: String,
    pub hour: i32,
    pub minute: i32,
    pub timezone: String,
    pub selection_mode: String,
    pub avoid_repeats: bool,
    pub last_published_date: String,
    pub last_published_id: String,
    pub last_published_at: i64,
    pub last_message_id: String,
}

impl Default for QuestionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            channel_id: String::new(),
            hour: -1,
            minute: -1,
            timezone: String::new(),
            selection_mode: "random".into(),
            avoid_repeats: true,
            last_published_date: String::new(),
            last_published_id: String::new(),
            last_published_at: 0,
            last_message_id: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QuestionPublication {
    pub question_id: String,
    pub question_text: String,
    pub message_id: String,
    pub channel_id: String,
    pub at: i64,
    pub scheduled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QuestionState {
    pub version: i32,
    pub questions: Vec<Question>,
    pub deck_ids: Vec<String>,
    pub publications: Vec<QuestionPublication>,
    pub settings: QuestionSettings,
}

impl Default for QuestionState {
    fn default() -> Self {
        Self {
            version: 2,
            questions: Vec::new(),
            deck_ids: Vec::new(),
            publications: Vec::new(),
            settings: QuestionSettings::default(),
        }
    }
}

pub struct QuestionData {
    store: JsonData<QuestionState>,
    data_dir: PathBuf,
}

impl QuestionData {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: JsonData::new(data_dir.join("question-deck.json")),
            data_dir,
        }
    }

    pub fn load(&self) {
        self.store.load();
        let empty = self.store.read(|s| s.questions.is_empty());
        if empty {
            self.migrate_legacy();
        }
    }

    fn migrate_legacy(&self) {
        let legacy = self.data_dir.join("questions.json");
        let Ok(text) = fs::read_to_string(&legacy) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let mut texts = Vec::new();
        fn collect(value: &Value, out: &mut Vec<String>) {
            match value {
                Value::Array(items) => {
                    for item in items {
                        match item {
                            Value::String(s) => out.push(s.clone()),
                            Value::Object(obj) => {
                                if let Some(text) = obj.get("text").and_then(Value::as_str) {
                                    out.push(text.to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Value::Object(obj) => {
                    if let Some(items) = obj.get("questions") {
                        collect(items, out);
                    }
                }
                _ => {}
            }
        }
        collect(&value, &mut texts);
        if texts.is_empty() {
            return;
        }
        let now = super::anime::epoch_seconds();
        self.store.write(|state| {
            let mut seen = HashSet::new();
            for (index, text) in texts.into_iter().enumerate() {
                let text = text.trim().to_string();
                if text.is_empty() || !seen.insert(text.to_lowercase()) {
                    continue;
                }
                state.questions.push(Question {
                    id: format!("q{}", index + 1),
                    text,
                    category: String::new(),
                    active: true,
                    created_at: now,
                    updated_at: now,
                    last_used_at: 0,
                    order: index as i32,
                });
            }
        });
    }

    pub fn save(&self) {
        self.store.save();
    }

    pub fn read<R>(&self, f: impl FnOnce(&QuestionState) -> R) -> R {
        self.store.read(f)
    }

    pub fn write<R>(&self, f: impl FnOnce(&mut QuestionState) -> R) -> R {
        self.store.write(f)
    }
}
