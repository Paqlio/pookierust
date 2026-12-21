use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("store");
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        ".{name}.tmp-{}-{counter}",
        std::process::id()
    ));
    let result = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub struct JsonData<T> {
    path: PathBuf,
    data: RwLock<Inner<T>>,
    save_lock: Mutex<()>,
}

struct Inner<T> {
    data: T,
    revision: u64,
    saved_revision: u64,
    loaded: bool,
}

impl<T: Serialize + DeserializeOwned + Default> JsonData<T> {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            data: RwLock::new(Inner {
                data: T::default(),
                revision: 0,
                saved_revision: 0,
                loaded: false,
            }),
            save_lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) {
        let loaded = if self.path.exists() {
            match fs::read_to_string(&self.path)
                .ok()
                .and_then(|text| serde_json::from_str::<T>(&text).ok())
            {
                Some(value) => value,
                None => {
                    tracing::error!(
                        "[Storage] Nie udalo sie wczytac {}. Przenosze uszkodzony plik.",
                        self.path.display()
                    );
                    let stamp = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    let backup = self.path.with_file_name(format!(
                        "{}.corrupt-{}",
                        self.path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("store"),
                        stamp
                    ));
                    let _ = fs::rename(&self.path, backup);
                    T::default()
                }
            }
        } else {
            T::default()
        };
        if let Ok(mut inner) = self.data.write() {
            inner.data = loaded;
            inner.saved_revision = inner.revision;
            inner.loaded = true;
        }
    }

    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let guard = self.data.read().unwrap_or_else(|e| e.into_inner());
        f(&guard.data)
    }

    pub fn write<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut guard = self.data.write().unwrap_or_else(|e| e.into_inner());
        let result = f(&mut guard.data);
        guard.revision = guard.revision.wrapping_add(1);
        result
    }

    pub fn mark_dirty(&self) {
        let mut guard = self.data.write().unwrap_or_else(|e| e.into_inner());
        guard.revision = guard.revision.wrapping_add(1);
    }

    pub fn needs_save(&self) -> bool {
        let guard = self.data.read().unwrap_or_else(|e| e.into_inner());
        guard.revision != guard.saved_revision || !self.path.exists()
    }

    pub fn save(&self) -> bool {
        let _save_guard = self
            .save_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (text, version) = {
            let guard = self.data.read().unwrap_or_else(|e| e.into_inner());
            if guard.revision == guard.saved_revision && self.path.exists() {
                return true;
            }
            let text = match serde_json::to_string(&guard.data) {
                Ok(text) => text,
                Err(err) => {
                    crate::metrics::metrics()
                        .disk_errors
                        .fetch_add(1, Ordering::Relaxed);
                    tracing::error!("[Storage] Blad serializacji {}: {err}", self.path.display());
                    return false;
                }
            };
            (text, guard.revision)
        };
        match atomic_write(&self.path, text.as_bytes()) {
            Ok(()) => {
                let mut guard = self.data.write().unwrap_or_else(|e| e.into_inner());
                guard.saved_revision = version;
                true
            }
            Err(err) => {
                crate::metrics::metrics()
                    .disk_errors
                    .fetch_add(1, Ordering::Relaxed);
                tracing::error!(
                    "[Storage] Nie udalo sie zapisac {}: {err}",
                    self.path.display()
                );
                false
            }
        }
    }
}

pub fn read_json_file<T: DeserializeOwned>(path: &Path) -> Option<T> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

pub fn write_json_file<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let text = serde_json::to_string(value).map_err(std::io::Error::other)?;
    atomic_write(path, text.as_bytes())
}
