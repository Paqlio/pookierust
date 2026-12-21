use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAGIC: i32 = 0x4C564C31;
const MAX_LEVEL: i32 = 1000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LevelEntry {
    #[serde(rename = "textLevel")]
    pub text_level: i32,
    #[serde(rename = "textXp")]
    pub text_xp: i64,
    #[serde(rename = "voiceLevel")]
    pub voice_level: i32,
    #[serde(rename = "voiceXp")]
    pub voice_xp: i64,
}

impl Default for LevelEntry {
    fn default() -> Self {
        Self {
            text_level: 1,
            text_xp: 0,
            voice_level: 1,
            voice_xp: 0,
        }
    }
}

impl LevelEntry {
    pub fn total_text(&self) -> i64 {
        cumulative(self.text_level) + self.text_xp
    }

    pub fn total_voice(&self) -> i64 {
        cumulative(self.voice_level) + self.voice_xp
    }

    pub fn total(&self) -> i64 {
        self.total_text() + self.total_voice()
    }
}

pub fn xp_needed(level: i32) -> i64 {
    200 * level as i64
}

fn cumulative(level: i32) -> i64 {
    let l = (level - 1) as i64;
    100 * l * (l + 1)
}

pub fn is_discord_id(id: &str) -> bool {
    id.len() >= 15 && id.len() <= 19 && id.bytes().all(|b| b.is_ascii_digit())
}

fn normalize_text(entry: &mut LevelEntry) {
    let mut guard = 0;
    while entry.text_level < MAX_LEVEL
        && entry.text_xp >= xp_needed(entry.text_level)
        && guard < MAX_LEVEL
    {
        entry.text_xp -= xp_needed(entry.text_level);
        entry.text_level += 1;
        guard += 1;
    }
    if entry.text_level >= MAX_LEVEL {
        entry.text_level = MAX_LEVEL;
        entry.text_xp = 0;
    }
}

fn normalize_voice(entry: &mut LevelEntry) {
    let mut guard = 0;
    while entry.voice_level < MAX_LEVEL
        && entry.voice_xp >= xp_needed(entry.voice_level)
        && guard < MAX_LEVEL
    {
        entry.voice_xp -= xp_needed(entry.voice_level);
        entry.voice_level += 1;
        guard += 1;
    }
    if entry.voice_level >= MAX_LEVEL {
        entry.voice_level = MAX_LEVEL;
        entry.voice_xp = 0;
    }
}

fn normalize(entry: &mut LevelEntry) {
    entry.text_level = entry.text_level.clamp(1, MAX_LEVEL);
    entry.voice_level = entry.voice_level.clamp(1, MAX_LEVEL);
    entry.text_xp = entry.text_xp.max(0);
    entry.voice_xp = entry.voice_xp.max(0);
    normalize_text(entry);
    normalize_voice(entry);
}

fn safe_add(base: i64, delta: i64) -> i64 {
    if delta > 0 {
        base.saturating_add(delta)
    } else {
        base.saturating_add(delta).max(0)
    }
}

struct TopCache {
    revision: u64,
    limit: usize,
    entries: Vec<(String, LevelEntry)>,
}

pub struct LevelData {
    data_dir: PathBuf,
    users: Mutex<HashMap<String, LevelEntry>>,
    revision: AtomicU64,
    saved_revision: AtomicU64,
    save_lock: Mutex<()>,
    top_total_cache: Mutex<Option<TopCache>>,
    rank_cache: Mutex<HashMap<String, (u64, [usize; 3])>>,
}

impl LevelData {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            users: Mutex::new(HashMap::new()),
            revision: AtomicU64::new(0),
            saved_revision: AtomicU64::new(0),
            save_lock: Mutex::new(()),
            top_total_cache: Mutex::new(None),
            rank_cache: Mutex::new(HashMap::new()),
        }
    }

    fn dat_file(&self) -> PathBuf {
        self.data_dir.join("levels.dat")
    }

    fn json_file(&self) -> PathBuf {
        self.data_dir.join("levels.json")
    }

    pub fn load(&self) {
        let dat = self.dat_file();
        if dat.exists() {
            match Self::parse_dat(&dat) {
                Ok(loaded) => {
                    let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
                    *users = loaded;
                    return;
                }
                Err(err) => {
                    tracing::error!("[Levels] Nie udalo sie wczytac levels.dat: {err}");
                    let _ = fs::copy(&dat, dat.with_file_name("levels.dat.corrupt"));
                }
            }
        }
        let json = self.json_file();
        if json.exists() {
            match fs::read_to_string(&json)
                .ok()
                .map(|text| serde_json::from_str::<Value>(&text))
            {
                Some(Ok(root)) => {
                    let parsed = parse_root(&root);
                    if !parsed.is_empty() {
                        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
                        *users = parsed;
                        drop(users);
                        self.mark_dirty();
                        self.save();
                        if self.saved_revision() == self.revision() && self.dat_file().exists() {
                            let _ = fs::rename(&json, json.with_file_name("levels.json.migrated"));
                        }
                        tracing::info!("[Levels] Zmigrowano dane z levels.json.");
                    }
                }
                Some(Err(err)) => {
                    tracing::error!("[Levels] Nie udalo sie zmigrowac levels.json: {err}")
                }
                None => {}
            }
        }
    }

    pub fn snapshot(&self, user_id: &str) -> Option<LevelEntry> {
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(user_id)
            .copied()
    }

    pub fn entry(&self, user_id: &str) -> LevelEntry {
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(user_id.to_string())
            .or_default()
            .to_owned()
    }

    pub fn ensure_entry(&self, user_id: &str) {
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(user_id.to_string())
            .or_default();
    }

    pub fn size(&self) -> usize {
        self.users.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn has_any_xp(&self) -> bool {
        self.users
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|e| e.text_xp > 0 || e.voice_xp > 0 || e.text_level > 1 || e.voice_level > 1)
    }

    pub fn set_level(&self, user_id: &str, text: bool, level: i32) {
        let safe = level.clamp(1, MAX_LEVEL);
        self.mutate_entry(user_id, |entry| {
            if text {
                entry.text_level = safe;
                entry.text_xp = 0;
            } else {
                entry.voice_level = safe;
                entry.voice_xp = 0;
            }
        });
    }

    pub fn set_state(&self, user_id: &str, text: bool, level: i32, xp: i64) {
        let safe = level.clamp(1, MAX_LEVEL);
        let safe_xp = xp.clamp(0, (xp_needed(safe) - 1).max(0));
        self.mutate_entry(user_id, |entry| {
            if text {
                entry.text_level = safe;
                entry.text_xp = safe_xp;
            } else {
                entry.voice_level = safe;
                entry.voice_xp = safe_xp;
            }
        });
    }

    fn mutate_entry(&self, user_id: &str, f: impl FnOnce(&mut LevelEntry)) {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        let entry = users.entry(user_id.to_string()).or_default();
        f(entry);
        normalize(entry);
        drop(users);
        self.mark_dirty();
    }

    pub fn add_xp(&self, user_id: &str, text: bool, amount: i64) -> i32 {
        if amount == 0 {
            return -1;
        }
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        let entry = users.entry(user_id.to_string()).or_default();
        let before = if text {
            entry.text_level
        } else {
            entry.voice_level
        };
        if text {
            entry.text_xp = safe_add(entry.text_xp, amount);
            normalize_text(entry);
        } else {
            entry.voice_xp = safe_add(entry.voice_xp, amount);
            normalize_voice(entry);
        }
        let after = if text {
            entry.text_level
        } else {
            entry.voice_level
        };
        drop(users);
        self.mark_dirty();
        if after > before { after } else { -1 }
    }

    pub fn reset_levels(&self, user_id: &str) {
        self.mutate_entry(user_id, |entry| *entry = LevelEntry::default());
    }

    pub fn reset(&self, user_id: &str, text: bool) {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = users.get_mut(user_id) {
            if text {
                entry.text_level = 1;
                entry.text_xp = 0;
            } else {
                entry.voice_level = 1;
                entry.voice_xp = 0;
            }
            drop(users);
            self.mark_dirty();
        }
    }

    pub fn rank(&self, user_id: &str) -> [usize; 3] {
        let revision = self.revision();
        if let Ok(cache) = self.rank_cache.lock()
            && let Some((cached_revision, ranks)) = cache.get(user_id)
            && *cached_revision == revision
        {
            return *ranks;
        }
        let ranks = {
            let users = self.users.lock().unwrap_or_else(|e| e.into_inner());
            let mine = users.get(user_id).copied().unwrap_or_default();
            let (tt, tv) = (mine.total_text(), mine.total_voice());
            let tt_total = tt + tv;
            let (mut total, mut text, mut voice) = (0, 0, 0);
            for live in users.values() {
                let lt = live.total_text();
                let lv = live.total_voice();
                if lt + lv > tt_total {
                    total += 1;
                }
                if lt > tt {
                    text += 1;
                }
                if lv > tv {
                    voice += 1;
                }
            }
            [total + 1, text + 1, voice + 1]
        };
        if let Ok(mut cache) = self.rank_cache.lock() {
            if cache.len() > 512 {
                cache.clear();
            }
            cache.insert(user_id.to_string(), (revision, ranks));
        }
        ranks
    }

    pub fn top(&self, metric: fn(&LevelEntry) -> i64, limit: usize) -> Vec<(String, LevelEntry)> {
        if limit == 0 {
            return Vec::new();
        }
        let users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        let mut entries: Vec<(String, LevelEntry)> = users
            .iter()
            .filter_map(|(id, entry)| {
                let value = metric(entry);
                (value > 0).then(|| (id.clone(), *entry))
            })
            .collect();
        entries.sort_by(|a, b| metric(&b.1).cmp(&metric(&a.1)).then_with(|| a.0.cmp(&b.0)));
        entries.truncate(limit);
        entries
    }

    pub fn top_total(&self, limit: usize) -> Vec<(String, LevelEntry)> {
        let revision = self.revision();
        if let Ok(cache) = self.top_total_cache.lock()
            && let Some(cached) = cache.as_ref()
            && cached.revision == revision
            && cached.limit == limit
        {
            return cached.entries.clone();
        }
        let entries = self.top(LevelEntry::total, limit);
        if let Ok(mut cache) = self.top_total_cache.lock() {
            *cache = Some(TopCache {
                revision,
                limit,
                entries: entries.clone(),
            });
        }
        entries
    }

    pub fn top_text(&self, limit: usize) -> Vec<(String, LevelEntry)> {
        self.top(LevelEntry::total_text, limit)
    }

    pub fn top_voice(&self, limit: usize) -> Vec<(String, LevelEntry)> {
        self.top(LevelEntry::total_voice, limit)
    }

    pub fn export_to(&self, path: &Path) -> Result<usize, String> {
        let users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        let map: serde_json::Map<String, Value> = users
            .iter()
            .map(|(id, entry)| {
                (
                    id.clone(),
                    serde_json::to_value(entry).unwrap_or(Value::Null),
                )
            })
            .collect();
        let count = map.len();
        let root = Value::Object(map);
        fs::write(
            path,
            serde_json::to_string(&root).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        Ok(count)
    }

    pub fn import_entries(&self, incoming: HashMap<String, LevelEntry>) -> usize {
        let mut affected = 0;
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        for (id, src) in incoming {
            if !is_discord_id(&id) {
                continue;
            }
            let target = users.entry(id).or_default();
            if src.total_text() > target.total_text() {
                target.text_level = src.text_level;
                target.text_xp = src.text_xp;
            }
            if src.total_voice() > target.total_voice() {
                target.voice_level = src.voice_level;
                target.voice_xp = src.voice_xp;
            }
            normalize(target);
            affected += 1;
        }
        if affected > 0 {
            drop(users);
            self.mark_dirty();
        }
        affected
    }

    pub fn parse_json_file(path: &Path) -> Result<HashMap<String, LevelEntry>, String> {
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let root: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(parse_root(&root))
    }

    pub fn parse_dat(path: &Path) -> Result<HashMap<String, LevelEntry>, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        let mut reader = BufReader::new(file);
        let mut magic = [0u8; 4];
        reader.read_exact(&mut magic).map_err(|e| e.to_string())?;
        if i32::from_be_bytes(magic) != MAGIC {
            return Err("Nieprawidlowy format levels.dat".into());
        }
        let mut count_buf = [0u8; 4];
        reader
            .read_exact(&mut count_buf)
            .map_err(|e| e.to_string())?;
        let count = i32::from_be_bytes(count_buf);
        if count < 0 || length != 8 + 32 * count as u64 {
            return Err("Nieprawidłowy rozmiar pliku levels.dat".into());
        }
        let mut loaded = HashMap::new();
        for _ in 0..count {
            let mut id_buf = [0u8; 8];
            reader.read_exact(&mut id_buf).map_err(|e| e.to_string())?;
            let id = i64::from_be_bytes(id_buf).to_string();
            let mut int_buf = [0u8; 4];
            let mut long_buf = [0u8; 8];
            reader.read_exact(&mut int_buf).map_err(|e| e.to_string())?;
            let text_level = i32::from_be_bytes(int_buf);
            reader
                .read_exact(&mut long_buf)
                .map_err(|e| e.to_string())?;
            let text_xp = i64::from_be_bytes(long_buf);
            reader.read_exact(&mut int_buf).map_err(|e| e.to_string())?;
            let voice_level = i32::from_be_bytes(int_buf);
            reader
                .read_exact(&mut long_buf)
                .map_err(|e| e.to_string())?;
            let voice_xp = i64::from_be_bytes(long_buf);
            let mut entry = LevelEntry {
                text_level,
                text_xp,
                voice_level,
                voice_xp,
            };
            normalize(&mut entry);
            if is_discord_id(&id) {
                loaded.insert(id, entry);
            }
        }
        Ok(loaded)
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn saved_revision(&self) -> u64 {
        self.saved_revision.load(Ordering::Acquire)
    }

    pub fn mark_dirty(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn save(&self) {
        let _save_guard = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        let version = self.revision();
        if version == self.saved_revision() && self.dat_file().exists() {
            return;
        }
        let snapshot: Vec<(String, LevelEntry)> = {
            let users = self.users.lock().unwrap_or_else(|e| e.into_inner());
            users
                .iter()
                .filter(|(id, _)| is_discord_id(id))
                .map(|(id, entry)| (id.clone(), *entry))
                .collect()
        };
        let tmp = self.data_dir.join("levels.dat.tmp");
        let write_result = (|| -> std::io::Result<()> {
            let file = File::create(&tmp)?;
            let mut out = BufWriter::new(file);
            out.write_all(&MAGIC.to_be_bytes())?;
            out.write_all(&(snapshot.len() as i32).to_be_bytes())?;
            for (id, entry) in &snapshot {
                let numeric: i64 = id.parse().unwrap_or(0);
                out.write_all(&numeric.to_be_bytes())?;
                out.write_all(&entry.text_level.to_be_bytes())?;
                out.write_all(&entry.text_xp.to_be_bytes())?;
                out.write_all(&entry.voice_level.to_be_bytes())?;
                out.write_all(&entry.voice_xp.to_be_bytes())?;
            }
            out.flush()?;
            out.get_ref().sync_all()?;
            drop(out);
            fs::rename(&tmp, self.dat_file())
        })();
        match write_result {
            Ok(()) => self.saved_revision.store(version, Ordering::Release),
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                crate::metrics::metrics()
                    .disk_errors
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::error!("[Levels] Nie udalo sie zapisac levels.dat: {err}");
            }
        }
    }
}

fn parse_root(root: &Value) -> HashMap<String, LevelEntry> {
    let mut result = HashMap::new();
    let mut object = root.as_object();
    let mut array = root.as_array();
    if let Some(obj) = object {
        if let Some(users) = obj.get("users").and_then(Value::as_object) {
            object = Some(users);
        } else if let Some(levels) = obj.get("levels").and_then(Value::as_object) {
            object = Some(levels);
        } else if let Some(data) = obj.get("data").and_then(Value::as_array) {
            array = Some(data);
            object = None;
        }
    }
    if let Some(items) = array {
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let id = ["id", "userId", "user_id", "user", "discordId"]
                .iter()
                .find_map(|key| obj.get(*key).and_then(value_as_string));
            if let Some(id) = id.filter(|id| is_discord_id(id)) {
                result.insert(id, entry_from(obj));
            }
        }
        return result;
    }
    if let Some(obj) = object {
        for (id, value) in obj {
            if !is_discord_id(id) {
                continue;
            }
            if let Some(entry_obj) = value.as_object() {
                result.insert(id.clone(), entry_from(entry_obj));
            }
        }
    }
    result
}

fn value_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn entry_from(obj: &serde_json::Map<String, Value>) -> LevelEntry {
    let number = |keys: &[&str]| -> i64 {
        keys.iter()
            .find_map(|key| {
                obj.get(*key).and_then(|v| match v {
                    Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
                    Value::String(s) => s.trim().parse().ok(),
                    _ => None,
                })
            })
            .unwrap_or(0)
    };
    let mut entry = LevelEntry {
        text_level: number(&["textLevel", "messageLevel", "msgLevel", "level", "lvl"])
            .clamp(1, MAX_LEVEL as i64) as i32,
        text_xp: number(&["textXp", "messageXp", "msgXp", "xp", "exp", "points"]).max(0),
        voice_level: number(&["voiceLevel", "vcLevel", "voicelevel"]).clamp(1, MAX_LEVEL as i64)
            as i32,
        voice_xp: number(&["voiceXp", "vcXp", "voicexp"]).max(0),
    };
    normalize(&mut entry);
    entry
}
