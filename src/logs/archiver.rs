use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

use crate::logs::database::MessageLogDatabase;
use crate::logs::panel::truncate_utf16_units;
use crate::logs::snapshot::{AttachmentSnapshot, AttachmentUpload};

const ALLOWED_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "mp4", "webm", "mov", "m4v", "mp3", "ogg", "wav",
    "m4a", "flac", "pdf", "zip", "tar", "gz", "txt", "json", "log", "csv", "md", "rar", "7z",
    "doc", "docx", "xls", "xlsx", "ppt", "pptx", "epub",
];

const MAX_QUEUE: usize = 200;

struct ArchiverInner {
    root: PathBuf,
    database: Arc<MessageLogDatabase>,
    disk_guard: Arc<Semaphore>,
    queue_size: AtomicUsize,
    downloaded: AtomicU64,
    failed: AtomicU64,
    closed: AtomicBool,
}

#[derive(Clone)]
pub struct AttachmentArchiver {
    inner: Arc<ArchiverInner>,
}

struct QueueGuard(Arc<ArchiverInner>);

impl Drop for QueueGuard {
    fn drop(&mut self) {
        self.0.queue_size.fetch_sub(1, Ordering::SeqCst);
    }
}

impl AttachmentArchiver {
    pub fn new(root: PathBuf, database: Arc<MessageLogDatabase>) -> Result<Self, String> {
        std::fs::create_dir_all(&root)
            .map_err(|err| format!("Nie mozna utworzyc katalogu zalacznikow: {err}"))?;
        Ok(Self {
            inner: Arc::new(ArchiverInner {
                root,
                database,
                disk_guard: Arc::new(Semaphore::new(1)),
                queue_size: AtomicUsize::new(0),
                downloaded: AtomicU64::new(0),
                failed: AtomicU64::new(0),
                closed: AtomicBool::new(false),
            }),
        })
    }

    pub async fn submit(
        &self,
        guild_id: &str,
        message_id: &str,
        upload: AttachmentUpload,
        log_attachments: bool,
    ) {
        if self.inner.closed.load(Ordering::SeqCst) || !log_attachments {
            return;
        }
        let initial = AttachmentSnapshot {
            attachment_id: upload.id.clone(),
            file_name: safe_file_name(&upload.file_name),
            content_type: upload.content_type.clone(),
            size: upload.size,
            width: upload.width,
            height: upload.height,
            url: upload.url.clone(),
            spoiler: upload.spoiler,
            storage_path: String::new(),
            sha256: String::new(),
            status: "pending".to_string(),
            error: String::new(),
        };
        if let Err(err) = self
            .inner
            .database
            .save_attachment(guild_id, message_id, &initial)
        {
            tracing::error!("[MessageLogs] Nie zapisano metadanych zalacznika: {err}");
            return;
        }
        let accepted = self
            .inner
            .queue_size
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |current| {
                if current >= MAX_QUEUE {
                    None
                } else {
                    Some(current + 1)
                }
            })
            .is_ok();
        if !accepted {
            self.inner.failed.fetch_add(1, Ordering::Relaxed);
            self.inner.save_attachment(
                guild_id,
                message_id,
                &initial,
                "skipped",
                Some("Kolejka pobierania jest pełna."),
                None,
                None,
                0,
            );
            return;
        }

        let inner = self.inner.clone();
        let guild_id = guild_id.to_string();
        let message_id = message_id.to_string();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _guard = QueueGuard(inner.clone());
                inner
                    .download(&guild_id, &message_id, &upload, &initial)
                    .await;
            });
        } else {
            self.inner.queue_size.fetch_sub(1, Ordering::SeqCst);
            self.inner.failed.fetch_add(1, Ordering::Relaxed);
            self.inner.save_attachment(
                guild_id.as_str(),
                message_id.as_str(),
                &initial,
                "failed",
                Some("Brak aktywnego runtime."),
                None,
                None,
                0,
            );
        }
    }

    pub fn downloaded(&self) -> u64 {
        self.inner.downloaded.load(Ordering::Relaxed)
    }

    pub fn failed(&self) -> u64 {
        self.inner.failed.load(Ordering::Relaxed)
    }

    pub fn queue_size(&self) -> usize {
        self.inner.queue_size.load(Ordering::Relaxed)
    }

    pub fn close(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
    }
}

impl ArchiverInner {
    async fn download(
        &self,
        guild_id: &str,
        message_id: &str,
        upload: &AttachmentUpload,
        initial: &AttachmentSnapshot,
    ) {
        if !allowed(upload) {
            self.save_attachment(
                guild_id,
                message_id,
                initial,
                "skipped",
                Some("Niedozwolony typ pliku."),
                None,
                None,
                0,
            );
            return;
        }
        let settings = match crate::state::try_state() {
            Some(state) => state.settings(),
            None => crate::config::Settings::default(),
        };
        let max_mb = settings.message_log_max_file_mb.max(1) as u64;
        let max_bytes = max_mb * 1024 * 1024;
        if upload.size > 0 && upload.size as u64 > max_bytes {
            let limit_error = format!("Plik przekracza limit {max_mb} MB.");
            self.save_attachment(
                guild_id,
                message_id,
                initial,
                "too_large",
                Some(limit_error.as_str()),
                None,
                None,
                0,
            );
            return;
        }
        if !trusted(&upload.url) {
            self.save_attachment(
                guild_id,
                message_id,
                initial,
                "failed",
                Some("Niezaufane zrodlo zalacznika."),
                None,
                None,
                0,
            );
            return;
        }
        let Ok(_permit) = self.disk_guard.clone().acquire_owned().await else {
            self.failed.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let archive_bytes = self.database.total_attachment_bytes().unwrap_or(0);
        let max_archive_mb = settings.message_log_max_archive_mb.max(64) as i64;
        let archive_limit = max_archive_mb * 1024 * 1024;
        if archive_bytes + upload.size > archive_limit {
            self.save_attachment(
                guild_id,
                message_id,
                initial,
                "no_space",
                Some("Przekroczono limit archiwum."),
                None,
                None,
                0,
            );
            return;
        }
        let temp = self
            .root
            .join(format!("download-{}.tmp", uuid::Uuid::new_v4()));
        if let Err(error) = self
            .fetch_and_store(guild_id, message_id, upload, initial, &temp, max_bytes)
            .await
        {
            self.failed.fetch_add(1, Ordering::Relaxed);
            let _ = tokio::fs::remove_file(&temp).await;
            self.save_attachment(
                guild_id,
                message_id,
                initial,
                "failed",
                Some(error.as_str()),
                None,
                None,
                0,
            );
            tracing::error!("[MessageLogs] Zalacznik nie zapisany: {error}");
        }
    }

    async fn fetch_and_store(
        &self,
        guild_id: &str,
        message_id: &str,
        upload: &AttachmentUpload,
        initial: &AttachmentSnapshot,
        temp: &Path,
        max_bytes: u64,
    ) -> Result<(), String> {
        let mut response = crate::utils::http::client()
            .get(upload.url.as_str())
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|err| err.to_string())?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!("HTTP {}", response.status()));
        }
        let mut file = tokio::fs::File::create(temp)
            .await
            .map_err(|err| err.to_string())?;
        let mut digest = Sha256::new();
        let mut total: u64 = 0;
        while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
            total += chunk.len() as u64;
            if total > max_bytes {
                return Err("Plik przekracza limit.".to_string());
            }
            digest.update(chunk.as_ref());
            file.write_all(chunk.as_ref())
                .await
                .map_err(|err| err.to_string())?;
        }
        file.flush().await.map_err(|err| err.to_string())?;
        drop(file);
        let hash = hex::encode(digest.finalize());
        if let Some(existing) = self
            .database
            .find_stored_path_by_sha(guild_id, &hash)
            .unwrap_or(None)
            && !existing.trim().is_empty()
            && Path::new(existing.as_str()).exists()
        {
            let _ = tokio::fs::remove_file(temp).await;
            self.save_attachment(
                guild_id,
                message_id,
                initial,
                "stored",
                None,
                Some(existing.as_str()),
                Some(hash.as_str()),
                total as i64,
            );
            return Ok(());
        }
        let target = self.target_path(guild_id, upload, &hash);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|err| err.to_string())?;
        }
        if target.exists() {
            let _ = tokio::fs::remove_file(&target).await;
        }
        tokio::fs::rename(temp, &target)
            .await
            .map_err(|err| err.to_string())?;
        let path_string = target.to_string_lossy().to_string();
        self.save_attachment(
            guild_id,
            message_id,
            initial,
            "stored",
            None,
            Some(path_string.as_str()),
            Some(hash.as_str()),
            total as i64,
        );
        self.downloaded.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn save_attachment(
        &self,
        guild_id: &str,
        message_id: &str,
        initial: &AttachmentSnapshot,
        status: &str,
        error: Option<&str>,
        path: Option<&str>,
        sha: Option<&str>,
        size: i64,
    ) {
        let updated = AttachmentSnapshot {
            attachment_id: initial.attachment_id.clone(),
            file_name: initial.file_name.clone(),
            content_type: initial.content_type.clone(),
            size: if size > 0 { size } else { initial.size },
            width: initial.width,
            height: initial.height,
            url: initial.url.clone(),
            spoiler: initial.spoiler,
            storage_path: path.unwrap_or("").to_string(),
            sha256: sha.unwrap_or("").to_string(),
            status: status.to_string(),
            error: error.unwrap_or("").to_string(),
        };
        if let Err(err) = self
            .database
            .save_attachment(guild_id, message_id, &updated)
        {
            tracing::error!("[MessageLogs] Nie zaktualizowano zalacznika: {err}");
        }
    }

    fn target_path(&self, guild_id: &str, upload: &AttachmentUpload, sha: &str) -> PathBuf {
        let name = safe_file_name(&upload.file_name);
        let extension = match name.rfind('.') {
            Some(dot) => name[dot..].to_ascii_lowercase(),
            None => ".bin".to_string(),
        };
        use chrono::Datelike;
        let date = chrono::Local::now().date_naive();
        self.root
            .join(guild_id)
            .join(date.year().to_string())
            .join(format!("{:02}", date.month()))
            .join(format!("{sha}{extension}"))
    }
}

fn allowed(upload: &AttachmentUpload) -> bool {
    let name = &upload.file_name;
    let Some(dot) = name.rfind('.') else {
        return false;
    };
    if dot >= name.len().saturating_sub(1) {
        return false;
    }
    let extension = name[dot + 1..].to_ascii_lowercase();
    ALLOWED_EXTENSIONS.contains(&extension.as_str())
}

fn trusted(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return false;
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    host == "cdn.discordapp.com"
        || host == "media.discordapp.net"
        || host.ends_with(".discordapp.com")
        || host.ends_with(".discordapp.net")
}

pub(crate) fn safe_file_name(name: &str) -> String {
    if name.trim().is_empty() {
        return "attachment.bin".to_string();
    }
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch == '\\' || ch == '/' || ch.is_control() {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    let truncated = truncate_utf16_units(trimmed, 120);
    if truncated.is_empty() {
        "attachment.bin".to_string()
    } else {
        truncated
    }
}
