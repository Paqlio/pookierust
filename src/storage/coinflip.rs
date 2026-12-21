use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::json::JsonData;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoinflipEntry {
    #[serde(default)]
    pub flips: i64,
    #[serde(default)]
    pub guesses: i64,
    #[serde(default)]
    pub wins: i64,
    #[serde(default)]
    pub streak: i32,
    #[serde(default)]
    pub best: i32,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct CoinflipMap(pub std::collections::HashMap<String, CoinflipEntry>);

pub struct CoinflipStats {
    store: JsonData<CoinflipMap>,
}

impl CoinflipStats {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: JsonData::new(data_dir.join("coinflips.json")),
        }
    }

    pub fn load(&self) {
        self.store.load();
    }

    pub fn save(&self) {
        self.store.save();
    }

    pub fn entry(&self, user_id: &str) -> CoinflipEntry {
        self.store
            .write(|map| map.0.entry(user_id.to_string()).or_default().clone())
    }

    pub fn find(&self, user_id: &str) -> Option<CoinflipEntry> {
        self.store.read(|map| map.0.get(user_id).cloned())
    }

    pub fn mark_dirty(&self) {
        self.store.mark_dirty();
    }

    pub fn mutate(&self, user_id: &str, f: impl FnOnce(&mut CoinflipEntry)) -> CoinflipEntry {
        self.store.write(|map| {
            let entry = map.0.entry(user_id.to_string()).or_default();
            f(entry);
            entry.clone()
        })
    }

    pub fn update(
        &self,
        user_id: &str,
        flips: i64,
        guesses: i64,
        wins: i64,
        streak: i32,
        best: i32,
    ) -> CoinflipEntry {
        let safe_flips = flips.max(0);
        let safe_guesses = guesses.max(0).min(safe_flips);
        let safe_wins = wins.max(0).min(safe_guesses);
        let safe_best = best.max(0).min(safe_wins as i32);
        let safe_streak = streak.max(0).min(safe_best);
        let entry = self.store.write(|map| {
            map.0.insert(
                user_id.to_string(),
                CoinflipEntry {
                    flips: safe_flips,
                    guesses: safe_guesses,
                    wins: safe_wins,
                    streak: safe_streak,
                    best: safe_best,
                },
            );
            map.0.get(user_id).cloned().unwrap_or_default()
        });
        self.store.save();
        entry
    }

    pub fn reset(&self, user_id: &str) {
        self.store.write(|map| {
            map.0.remove(user_id);
        });
        self.store.save();
    }

    pub fn rank(&self, user_id: &str) -> usize {
        self.store.read(|map| {
            let best = map.0.get(user_id).map(|e| e.best).unwrap_or(0);
            map.0.values().filter(|e| e.best > best).count() + 1
        })
    }

    pub fn snapshot(&self) -> Vec<serde_json::Value> {
        let mut items: Vec<CoinflipEntryWithId> = self.store.read(|map| {
            map.0
                .iter()
                .filter(|(_, stats)| stats.flips > 0)
                .map(|(id, stats)| CoinflipEntryWithId {
                    id: id.clone(),
                    flips: stats.flips,
                    guesses: stats.guesses,
                    wins: stats.wins,
                    streak: stats.streak,
                    best: stats.best,
                })
                .collect()
        });
        items.sort_by_key(|a| std::cmp::Reverse(a.flips));
        items
            .into_iter()
            .filter_map(|item| serde_json::to_value(item).ok())
            .collect()
    }
}

#[derive(Serialize)]
struct CoinflipEntryWithId {
    id: String,
    flips: i64,
    guesses: i64,
    wins: i64,
    streak: i32,
    best: i32,
}
