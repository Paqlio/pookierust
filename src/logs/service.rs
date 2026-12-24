use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use serenity::all::{
    Context, CreateAllowedMentions, CreateComponent, CreateMessage, GenericChannelId,
    GenericGuildChannelRef, GuildChannelRef, GuildId, Message, MessageFlags, MessageId,
};
use serenity::model::guild::audit_log::{Action as AuditAction, MessageAction};
use tokio::sync::mpsc;

use crate::config::Settings;
use crate::logs::archiver::AttachmentArchiver;
use crate::logs::cache::MessageLogCache;
use crate::logs::database::{AttachmentRow, LogRow, MessageLogDatabase, StoredMessage, VersionRow};
use crate::logs::panel::{DELETE_COLOR, MessageLogPanelBuilder, action_row, escape_html};
use crate::logs::snapshot::{AttachmentUpload, MessageSnapshot, build_snapshot};
use crate::ui::{Panel, link_button};

type WriteJob = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

struct ServiceCounters {
    received: AtomicU64,
    skipped: AtomicU64,
    missed: AtomicU64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetails {
    pub stored: StoredMessage,
    pub versions: Vec<VersionRow>,
    pub attachments: Vec<AttachmentRow>,
}

pub struct MessageLogService {
    database: Arc<MessageLogDatabase>,
    cache: MessageLogCache,
    archiver: AttachmentArchiver,
    panels: MessageLogPanelBuilder,
    archive_root: PathBuf,
    counters: Arc<ServiceCounters>,
    writer_tx: mpsc::Sender<WriteJob>,
    writer_rx: Mutex<Option<mpsc::Receiver<WriteJob>>>,
    cleanup_started: AtomicBool,
    closed: AtomicBool,
}

static SERVICE: OnceLock<MessageLogService> = OnceLock::new();

pub fn service() -> &'static MessageLogService {
    let service = SERVICE.get_or_init(|| {
        let data_dir = crate::state::try_state()
            .map(|state| state.data_dir.clone())
            .unwrap_or_else(|| PathBuf::from("data"));
        MessageLogService::new(&data_dir)
    });
    service.ensure_started();
    service
}

pub fn try_service() -> Option<&'static MessageLogService> {
    SERVICE.get()
}

pub fn dashboard_url(guild_id: &str) -> String {
    let base = crate::state::try_state()
        .map(|state| state.settings().web_public_url)
        .unwrap_or_else(|| "http://localhost:8085".to_string());
    let base = if base.trim().is_empty() {
        "http://localhost:8085".to_string()
    } else {
        base.trim().trim_end_matches('/').to_string()
    };
    format!("{base}/logs?guild={guild_id}")
}

impl MessageLogService {
    pub fn new(data_folder: &Path) -> Self {
        let archive_root = data_folder.join("message-logs");
        let database = Arc::new(
            MessageLogDatabase::new(data_folder.join("message-logs.db"))
                .expect("Nie mozna otworzyc bazy message-logs.db"),
        );
        let archiver = AttachmentArchiver::new(archive_root.clone(), database.clone())
            .expect("Nie mozna utworzyc katalogu zalacznikow");
        let (writer_tx, writer_rx) = mpsc::channel::<WriteJob>(1000);
        Self {
            database,
            cache: MessageLogCache::new(2000),
            archiver,
            panels: MessageLogPanelBuilder,
            archive_root,
            counters: Arc::new(ServiceCounters {
                received: AtomicU64::new(0),
                skipped: AtomicU64::new(0),
                missed: AtomicU64::new(0),
            }),
            writer_tx,
            writer_rx: Mutex::new(Some(writer_rx)),
            cleanup_started: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        }
    }

    pub fn start(&self) {
        self.ensure_started();
    }

    pub async fn flush_async(&self) {
        self.ensure_started();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let job: WriteJob = Box::pin(async move {
            let _ = tx.send(());
            Ok(())
        });
        match tokio::time::timeout(Duration::from_secs(10), self.writer_tx.send(job)).await {
            Ok(Ok(())) => {
                if tokio::time::timeout(Duration::from_secs(10), rx)
                    .await
                    .is_err()
                {
                    tracing::warn!(
                        "[MessageLogs] Przekroczono czas oczekiwania na oproznienie kolejki zapisu."
                    );
                }
            }
            Ok(Err(_)) => tracing::warn!("[MessageLogs] Kanal zapisu jest zamkniety."),
            Err(_) => tracing::warn!("[MessageLogs] Kolejka zapisu pelna podczas zamykania."),
        }
    }

    pub async fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.flush_async().await;
        self.archiver.close();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.archiver.queue_size() > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if self.archiver.queue_size() > 0 {
            tracing::warn!(
                "[MessageLogs] {} pobran zalacznikow nie zakonczono przed zamknieciem.",
                self.archiver.queue_size()
            );
        }
        let database = self.database.clone();
        let _ = tokio::task::spawn_blocking(move || database.close()).await;
    }

    pub fn flush(&self) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        self.ensure_started();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let job: WriteJob = Box::pin(async move {
            let _ = tx.send(());
            Ok(())
        });
        if self.writer_tx.try_send(job).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(10));
        }
    }

    pub fn close(&self) {
        self.flush();
        self.closed.store(true, Ordering::SeqCst);
        self.archiver.close();
        self.database.close();
    }

    fn ensure_started(&self) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let receiver = {
            let mut guard = self
                .writer_rx
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.take()
        };
        if let Some(mut receiver) = receiver {
            let counters = self.counters.clone();
            let spawned = std::thread::Builder::new()
                .name("pookierust-logs".into())
                .spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        tracing::error!("[MessageLogs] Nie udalo sie utworzyc runtime zapisu.");
                        return;
                    };
                    runtime.block_on(async move {
                        while let Some(job) = receiver.recv().await {
                            if let Err(err) = job.await {
                                counters.skipped.fetch_add(1, Ordering::SeqCst);
                                tracing::error!("[MessageLogs] Zapis nie powiodl sie: {err}");
                            }
                        }
                    });
                });
            if spawned.is_err() {
                tracing::error!("[MessageLogs] Nie udalo sie uruchomic watku zapisu.");
            }
        }
        if !self.cleanup_started.load(Ordering::SeqCst)
            && !self.cleanup_started.swap(true, Ordering::SeqCst)
        {
            handle.spawn(async move {
                tracing::info!("[MessageLogs] Archiwum SQLite uruchomione.");
                tokio::time::sleep(Duration::from_secs(600)).await;
                loop {
                    let _ =
                        crate::systems::scheduler::run("message_logs_cleanup", "schedule", async {
                            tokio::task::spawn_blocking(|| {
                                crate::logs::service().cleanup();
                            })
                            .await
                            .map_err(|err| {
                                format!("Porządkowanie archiwum nie powiodło się: {err}")
                            })
                        })
                        .await;
                    tokio::time::sleep(Duration::from_secs(21_600)).await;
                }
            });
        }
    }

    async fn submit_write<F>(&self, future: F)
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        self.ensure_started();
        let job: WriteJob = Box::pin(future);
        match tokio::time::timeout(Duration::from_secs(2), self.writer_tx.send(job)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                self.counters.skipped.fetch_add(1, Ordering::SeqCst);
                crate::metrics::metrics()
                    .log_dropped
                    .fetch_add(1, Ordering::Relaxed);
                tracing::error!("[MessageLogs] Nie zakolejkowano zapisu: kanal zamkniety.");
            }
            Err(_) => {
                self.counters.skipped.fetch_add(1, Ordering::SeqCst);
                crate::metrics::metrics()
                    .log_dropped
                    .fetch_add(1, Ordering::Relaxed);
                tracing::error!(
                    "[MessageLogs] Kolejka zapisu pelna - przekroczono czas backpressure."
                );
            }
        }
    }

    pub fn database(&self) -> &MessageLogDatabase {
        self.database.as_ref()
    }

    pub fn database_arc(&self) -> Arc<MessageLogDatabase> {
        self.database.clone()
    }

    pub fn panels(&self) -> &MessageLogPanelBuilder {
        &self.panels
    }

    pub fn archiver(&self) -> &AttachmentArchiver {
        &self.archiver
    }

    pub fn cache(&self) -> &MessageLogCache {
        &self.cache
    }

    pub async fn on_message_received(&self, ctx: &Context, message: &Message) {
        let settings = crate::state::state().settings_shared();
        if message.guild_id.is_none() || !should_archive(ctx, &settings, message) {
            return;
        }
        let Some(snapshot) = build_snapshot(ctx, message) else {
            return;
        };
        self.cache.put(snapshot.clone());
        self.counters.received.fetch_add(1, Ordering::Relaxed);
        let uploads: Vec<AttachmentUpload> = message
            .attachments
            .iter()
            .map(AttachmentUpload::from_attachment)
            .collect();
        let db = self.database.clone();
        let archiver = self.archiver.clone();
        let log_attachments = settings.message_log_attachments;
        self.submit_write(async move {
            db.save_message(&snapshot).map_err(|err| err.to_string())?;
            if log_attachments {
                let guild_id = snapshot.guild_id.clone();
                let message_id = snapshot.message_id.clone();
                for upload in uploads {
                    archiver
                        .submit(&guild_id, &message_id, upload, log_attachments)
                        .await;
                }
            }
            Ok(())
        })
        .await;
    }

    pub async fn on_message_update(
        &self,
        ctx: &Context,
        _old_if_available: Option<&Message>,
        message: &Message,
    ) {
        let Some(guild_id) = message.guild_id else {
            return;
        };
        let settings = crate::state::state().settings_shared();
        if !should_archive(ctx, &settings, message) {
            return;
        }
        let Some(new_snapshot) = build_snapshot(ctx, message) else {
            return;
        };
        let uploads: Vec<AttachmentUpload> = message
            .attachments
            .iter()
            .map(AttachmentUpload::from_attachment)
            .collect();
        let channel_name = channel_name(ctx, guild_id, message.channel_id);
        let ctx = ctx.clone();
        let db = self.database.clone();
        let cache = self.cache.clone();
        let archiver = self.archiver.clone();
        let settings_for_write = settings.clone();
        self.submit_write(async move {
            let old = match cache.get(&new_snapshot.message_id) {
                Some(snapshot) => Some(snapshot),
                None => match db.find_message(&new_snapshot.guild_id, &new_snapshot.message_id) {
                    Ok(found) => found.map(|stored| stored.snapshot),
                    Err(err) => {
                        tracing::error!("[MessageLogs] Odczyt snapshotu: {err}");
                        None
                    }
                },
            };
            let Some(old) = old else {
                cache.put(new_snapshot.clone());
                db.save_message(&new_snapshot)
                    .map_err(|err| err.to_string())?;
                return Ok(());
            };
            if same_content(&old, &new_snapshot) {
                return Ok(());
            }
            let version = old.edit_count + 1;
            let edited_at = Utc::now().timestamp_millis();
            let mut updated = new_snapshot.clone();
            updated.edited_at = edited_at;
            updated.edit_count = version;
            let old_attachments_json =
                serde_json::to_string(&old.attachments).unwrap_or_else(|_| "[]".to_string());
            db.add_version(
                &updated.guild_id,
                &updated.message_id,
                version,
                &old.content,
                &old_attachments_json,
                updated.edited_at,
                settings_for_write.message_log_max_versions,
            )
            .map_err(|err| err.to_string())?;
            db.save_event(
                &updated.guild_id,
                "edit",
                Some(updated.message_id.as_str()),
                Some(updated.channel_id.as_str()),
                Some(updated.author_id.as_str()),
                Some(updated.author_name.as_str()),
                updated.edited_at,
                1,
                None,
            )
            .map_err(|err| err.to_string())?;
            db.save_message(&updated).map_err(|err| err.to_string())?;
            cache.put(updated.clone());

            for upload in uploads {
                let attachment_id = upload.id.clone();
                if !old
                    .attachments
                    .iter()
                    .any(|item| item.attachment_id == attachment_id)
                {
                    archiver
                        .submit(
                            &updated.guild_id,
                            &updated.message_id,
                            upload,
                            settings_for_write.message_log_attachments,
                        )
                        .await;
                }
            }

            let Some(log_channel) = resolve_log_channel(
                &settings_for_write,
                &settings_for_write.message_log_edit_channel,
                &settings_for_write.message_log_delete_channel,
            ) else {
                return Ok(());
            };
            let stored = StoredMessage {
                snapshot: updated.clone(),
                deleted_at: 0,
                deleted_by: None,
            };
            let diff = attachment_diff(&old, &updated);
            let dash = dashboard_url(&updated.guild_id);
            let panel = MessageLogPanelBuilder.edit(
                &stored,
                version,
                &old.content,
                &updated.content,
                &updated.author_name,
                &channel_name,
                &diff,
                &dash,
            );
            send_log(&ctx, log_channel, panel, "edycji", &dash).await;
            Ok(())
        })
        .await;
    }

    pub async fn on_message_delete(
        &self,
        ctx: &Context,
        channel_id: GenericChannelId,
        message_id: MessageId,
        guild_id: GuildId,
    ) {
        let settings = crate::state::state().settings_shared();
        if !channel_allowed(ctx, &settings, guild_id, channel_id) {
            return;
        }
        let channel_name = channel_name(ctx, guild_id, channel_id);
        let message_id_text = message_id.to_string();
        let guild_id_text = guild_id.to_string();
        let ctx = ctx.clone();
        let db = self.database.clone();
        let cache = self.cache.clone();
        let counters = self.counters.clone();
        self.submit_write(async move {
            let Some(stored) = load_stored(&db, &cache, &guild_id_text, &message_id_text) else {
                counters.missed.fetch_add(1, Ordering::SeqCst);
                if let Some(log_channel) = resolve_log_channel(
                    &settings,
                    &settings.message_log_delete_channel,
                    &settings.mod_log_channel,
                ) {
                    let now = Utc::now().timestamp();
                    let dash = dashboard_url(&guild_id_text);
                    let panel = Panel::new("", DELETE_COLOR)
                        .text("## Wiadomość usunięta")
                        .text(format!(
                            "-# Nie posiadamy snapshotu tej wiadomości.\n**Kanał:** {channel_name}\n**ID:** `{message_id_text}`\n**Usunięto:** <t:{now}:F>"
                        ))
                        .row(action_row(vec![link_button(dash.as_str(), "Dashboard")]));
                    send_log(&ctx, log_channel, panel, "usunięcia", &dash).await;
                }
                return Ok(());
            };
            cache.remove(&message_id_text);
            let executor = resolve_executor(
                &ctx,
                guild_id,
                AuditAction::Message(MessageAction::Delete),
                message_id.get(),
                15_000,
            )
            .await;
            let deleted_at = Utc::now().timestamp_millis();
            db.mark_deleted(
                &guild_id_text,
                &message_id_text,
                deleted_at,
                executor.as_deref(),
            )
            .map_err(|err| err.to_string())?;
            let attachments_json = serde_json::to_string(&stored.snapshot.attachments)
                .unwrap_or_else(|_| "[]".to_string());
            db.save_event(
                &guild_id_text,
                "delete",
                Some(message_id_text.as_str()),
                Some(stored.snapshot.channel_id.as_str()),
                None,
                executor.as_deref(),
                deleted_at,
                1,
                Some(attachments_json.as_str()),
            )
            .map_err(|err| err.to_string())?;
            let attachments = db
                .attachments(&guild_id_text, &message_id_text)
                .map_err(|err| err.to_string())?;
            let Some(log_channel) = resolve_log_channel(
                &settings,
                &settings.message_log_delete_channel,
                &settings.mod_log_channel,
            ) else {
                return Ok(());
            };
            let stored = StoredMessage {
                snapshot: stored.snapshot,
                deleted_at,
                deleted_by: executor.clone(),
            };
            let dash = dashboard_url(&guild_id_text);
            let panel = MessageLogPanelBuilder.delete(
                &stored,
                &attachments,
                executor.as_deref(),
                &channel_name,
                &dash,
            );
            send_log(&ctx, log_channel, panel, "usunięcia", &dash).await;
            Ok(())
        }).await;
    }

    pub async fn on_bulk_delete(
        &self,
        ctx: &Context,
        channel_id: GenericChannelId,
        message_ids: &[MessageId],
        guild_id: GuildId,
    ) {
        let settings = crate::state::state().settings_shared();
        if !channel_allowed(ctx, &settings, guild_id, channel_id) {
            return;
        }
        let ids: Vec<String> = message_ids.iter().map(|id| id.to_string()).collect();
        let total_ids = message_ids.len() as i64;
        let guild_id_text = guild_id.to_string();
        let channel_id_text = channel_id.to_string();
        let channel_name = channel_name(ctx, guild_id, channel_id);
        let ctx = ctx.clone();
        let db = self.database.clone();
        let cache = self.cache.clone();
        self.submit_write(async move {
            let mut authors: HashSet<String> = HashSet::new();
            let mut attachments: i64 = 0;
            let mut from = i64::MAX;
            let mut to = 0i64;
            let now = Utc::now().timestamp_millis();
            for id in &ids {
                if let Some(stored) = load_stored(&db, &cache, &guild_id_text, id) {
                    let snapshot = stored.snapshot;
                    authors.insert(snapshot.author_id.clone());
                    attachments += snapshot.attachments.len() as i64;
                    from = from.min(snapshot.created_at);
                    to = to.max(snapshot.created_at);
                    db.mark_deleted(&guild_id_text, id, now, None)
                        .map_err(|err| err.to_string())?;
                }
            }
            if from == i64::MAX {
                from = now;
            }
            let executor = resolve_executor(
                &ctx,
                guild_id,
                AuditAction::Message(MessageAction::BulkDelete),
                channel_id.get(),
                20_000,
            )
            .await;
            let payload = json!({
                "authors": authors.len(),
                "attachments": attachments,
                "from": from,
                "to": to,
            })
            .to_string();
            db.save_event(
                &guild_id_text,
                "bulk",
                None,
                Some(channel_id_text.as_str()),
                None,
                executor.as_deref(),
                now,
                total_ids,
                Some(payload.as_str()),
            )
            .map_err(|err| err.to_string())?;
            let Some(log_channel) = resolve_log_channel(
                &settings,
                &settings.message_log_bulk_channel,
                &settings.message_log_delete_channel,
            ) else {
                return Ok(());
            };
            let dash = dashboard_url(&guild_id_text);
            let panel = MessageLogPanelBuilder.bulk(
                &guild_id_text,
                &channel_id_text,
                &channel_name,
                total_ids,
                authors.len() as i64,
                from,
                to,
                attachments,
                executor.as_deref(),
                &dash,
            );
            send_log(&ctx, log_channel, panel, "masowego usunięcia", &dash).await;
            Ok(())
        })
        .await;
    }

    pub fn purge(&self, guild_id: &str, message_id: &str) -> Result<(), String> {
        let attachments = self
            .database
            .attachments(guild_id, message_id)
            .map_err(|err| err.to_string())?;
        for row in attachments {
            let path = row.attachment.storage_path;
            if !path.trim().is_empty()
                && self
                    .database
                    .count_path_references(&path)
                    .map_err(|err| err.to_string())?
                    <= 1
            {
                let _ = std::fs::remove_file(&path);
            }
        }
        self.database
            .purge_message(guild_id, message_id)
            .map_err(|err| err.to_string())?;
        self.cache.remove(message_id);
        Ok(())
    }

    pub fn cleanup(&self) {
        let settings = match crate::state::try_state() {
            Some(state) => state.settings(),
            None => Settings::default(),
        };
        let now = Utc::now().timestamp_millis();
        let message_cutoff = now - (settings.message_log_retention_days.max(1) as i64) * 86_400_000;
        let attachment_cutoff =
            now - (settings.message_log_attachment_retention_days.max(1) as i64) * 86_400_000;
        if let Ok(expired) = self.database.expired_attachments(attachment_cutoff) {
            for row in expired {
                let path = row.attachment.storage_path;
                if !path.trim().is_empty()
                    && self.database.count_path_references(&path).unwrap_or(0) <= 1
                {
                    let _ = std::fs::remove_file(&path);
                }
                let _ = self
                    .database
                    .delete_attachment(&row.guild_id, &row.attachment.attachment_id);
            }
        }
        let mut guilds: HashSet<String> = self
            .database
            .guild_ids()
            .unwrap_or_default()
            .into_iter()
            .collect();
        if let Some(ctx) = crate::runtime::context() {
            for guild_id in ctx.cache.guilds() {
                guilds.insert(guild_id.to_string());
            }
        }
        for guild_id in guilds {
            if let Ok(ids) = self.database.message_ids_before(&guild_id, message_cutoff) {
                for message_id in ids {
                    if let Ok(rows) = self.database.attachments(&guild_id, &message_id) {
                        for row in rows {
                            let path = row.attachment.storage_path;
                            if !path.trim().is_empty()
                                && self.database.count_path_references(&path).unwrap_or(0) <= 1
                            {
                                let _ = std::fs::remove_file(&path);
                            }
                        }
                    }
                    let _ = self.database.purge_message(&guild_id, &message_id);
                }
            }
        }
    }

    pub fn stats(&self, guild_id: &str) -> Value {
        let stats = match self.database.stats(guild_id) {
            Ok(stats) => stats,
            Err(err) => return json!({ "error": err.to_string() }),
        };
        let disk_free = usable_space(&self.archive_root);
        let database_bytes = std::fs::metadata(self.database.file())
            .map(|meta| meta.len())
            .unwrap_or(0);
        json!({
            "messages": stats.messages,
            "deleted": stats.deleted,
            "attachments": stats.attachments,
            "attachmentBytes": stats.attachment_bytes,
            "events": stats.events,
            "cacheSize": self.cache.size(),
            "cacheHitRate": self.cache.hit_rate(),
            "cacheHits": self.cache.hits(),
            "cacheMisses": self.cache.misses(),
            "queue": self.archiver.queue_size(),
            "failedDownloads": self.archiver.failed(),
            "received": self.counters.received.load(Ordering::Relaxed),
            "skipped": self.counters.skipped.load(Ordering::Relaxed),
            "missed": self.counters.missed.load(Ordering::Relaxed),
            "diskFree": disk_free,
            "walBytes": self.database.wal_bytes(),
            "databaseBytes": database_bytes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn list_events(
        &self,
        guild_id: &str,
        search: Option<&str>,
        author_id: Option<&str>,
        channel_id: Option<&str>,
        kind: Option<&str>,
        from: i64,
        to: i64,
        attachments_only: bool,
        page: i32,
        per_page: i32,
    ) -> Result<Vec<LogRow>, String> {
        self.database
            .list(
                guild_id,
                search,
                author_id,
                channel_id,
                kind,
                from,
                to,
                attachments_only,
                page,
                per_page,
            )
            .map_err(|err| err.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn count_events(
        &self,
        guild_id: &str,
        search: Option<&str>,
        author_id: Option<&str>,
        channel_id: Option<&str>,
        kind: Option<&str>,
        from: i64,
        to: i64,
        attachments_only: bool,
    ) -> Result<i64, String> {
        self.database
            .count(
                guild_id,
                search,
                author_id,
                channel_id,
                kind,
                from,
                to,
                attachments_only,
            )
            .map_err(|err| err.to_string())
    }

    pub fn message_details(
        &self,
        guild_id: &str,
        message_id: &str,
    ) -> Result<Option<MessageDetails>, String> {
        let Some(stored) = self
            .database
            .find_message(guild_id, message_id)
            .map_err(|err| err.to_string())?
        else {
            return Ok(None);
        };
        let versions = self
            .database
            .versions(guild_id, message_id)
            .map_err(|err| err.to_string())?;
        let attachments = self
            .database
            .attachments(guild_id, message_id)
            .map_err(|err| err.to_string())?;
        Ok(Some(MessageDetails {
            stored,
            versions,
            attachments,
        }))
    }

    pub fn transcript(
        &self,
        guild_id: &str,
        channel_id: &str,
        from: i64,
        to: i64,
        format: &str,
    ) -> Result<Vec<u8>, String> {
        let rows = self
            .database
            .range(guild_id, channel_id, from, to, 500)
            .map_err(|err| err.to_string())?;
        Ok(transcript_bytes(&rows, format))
    }

    pub fn message_transcript(
        &self,
        guild_id: &str,
        message_id: &str,
        format: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let Some(stored) = self
            .database
            .find_message(guild_id, message_id)
            .map_err(|err| err.to_string())?
        else {
            return Ok(None);
        };
        let snapshot = &stored.snapshot;
        let body = match format.to_ascii_lowercase().as_str() {
            "txt" => snapshot.content.clone(),
            "json" => serde_json::to_string(&log_entry_json(&stored, guild_id))
                .unwrap_or_else(|_| "{}".to_string()),
            _ => format!(
                "<!doctype html><meta charset=\"utf-8\"><title>Transcript</title><pre>{}</pre>",
                escape_html(&snapshot.content)
            ),
        };
        Ok(Some(body.into_bytes()))
    }
}

pub fn log_entry_json(stored: &StoredMessage, guild_id: &str) -> Value {
    let snapshot = &stored.snapshot;
    json!({
        "id": snapshot.message_id,
        "channelId": snapshot.channel_id,
        "threadId": snapshot.thread_id,
        "authorId": snapshot.author_id,
        "author": snapshot.author_name,
        "avatar": snapshot.author_avatar,
        "content": snapshot.content,
        "createdAt": snapshot.created_at,
        "editedAt": snapshot.edited_at,
        "deletedAt": stored.deleted_at,
        "deletedBy": stored.deleted_by,
        "editCount": snapshot.edit_count,
        "stickerJson": snapshot.sticker_json,
        "replyMessageId": snapshot.reply_message_id,
        "webhookId": snapshot.webhook_id,
        "messageType": snapshot.message_type,
        "jumpUrl": format!(
            "https://discord.com/channels/{}/{}/{}",
            guild_id, snapshot.channel_id, snapshot.message_id
        ),
    })
}

fn load_stored(
    db: &MessageLogDatabase,
    cache: &MessageLogCache,
    guild_id: &str,
    message_id: &str,
) -> Option<StoredMessage> {
    if let Some(snapshot) = cache.get(message_id) {
        return Some(StoredMessage {
            snapshot,
            deleted_at: 0,
            deleted_by: None,
        });
    }
    match db.find_message(guild_id, message_id) {
        Ok(found) => found,
        Err(err) => {
            tracing::error!("[MessageLogs] Odczyt snapshotu: {err}");
            None
        }
    }
}

fn same_content(old: &MessageSnapshot, current: &MessageSnapshot) -> bool {
    if old.content != current.content {
        return false;
    }
    if old.sticker_json != current.sticker_json {
        return false;
    }
    if old.attachments.len() != current.attachments.len() {
        return false;
    }
    old.attachments
        .iter()
        .zip(current.attachments.iter())
        .all(|(left, right)| left.attachment_id == right.attachment_id)
}

fn attachment_diff(old: &MessageSnapshot, current: &MessageSnapshot) -> String {
    let old_names: Vec<&str> = old
        .attachments
        .iter()
        .map(|item| item.file_name.as_str())
        .collect();
    let new_names: Vec<&str> = current
        .attachments
        .iter()
        .map(|item| item.file_name.as_str())
        .collect();
    let added: Vec<&str> = new_names
        .iter()
        .copied()
        .filter(|name| !old_names.contains(name))
        .collect();
    let removed: Vec<&str> = old_names
        .iter()
        .copied()
        .filter(|name| !new_names.contains(name))
        .collect();
    let mut text = String::new();
    if !added.is_empty() {
        text.push('+');
        text.push_str(&added.join(", "));
    }
    if !removed.is_empty() {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push('-');
        text.push_str(&removed.join(", "));
    }
    text
}

fn should_archive(ctx: &Context, settings: &Settings, message: &Message) -> bool {
    let Some(guild_id) = message.guild_id else {
        return false;
    };
    if message.webhook_id.is_some() {
        if !settings.message_log_webhooks {
            return false;
        }
    } else if message.author.bot() && !settings.message_log_bots {
        return false;
    }
    if !channel_allowed(ctx, settings, guild_id, message.channel_id) {
        return false;
    }
    let roles: Vec<_> = message
        .member
        .as_ref()
        .map(|member| member.roles.iter().copied().collect())
        .unwrap_or_default();
    if roles.iter().any(|role| {
        settings
            .message_log_excluded_roles
            .iter()
            .any(|id| id == &role.to_string())
    }) {
        return false;
    }
    true
}

fn channel_allowed(
    ctx: &Context,
    settings: &Settings,
    guild_id: GuildId,
    channel_id: GenericChannelId,
) -> bool {
    let id_string = channel_id.to_string();
    if settings
        .message_log_excluded_channels
        .iter()
        .any(|id| id == &id_string)
    {
        return false;
    }
    if let Some(guild) = ctx.cache.guild(guild_id)
        && let Some(channel) = guild.channel(channel_id)
    {
        let parent_id = match channel {
            GenericGuildChannelRef::Channel(GuildChannelRef::Viewable(gc)) => gc.parent_id,
            GenericGuildChannelRef::Channel(GuildChannelRef::Obfuscated(oc)) => oc.parent_id,
            GenericGuildChannelRef::Thread(thread) => Some(thread.parent_id),
        };
        if let Some(parent_id) = parent_id {
            let parent = parent_id.to_string();
            if settings
                .message_log_excluded_categories
                .iter()
                .any(|id| id == &parent)
            {
                return false;
            }
        }
    }
    true
}

fn channel_name(ctx: &Context, guild_id: GuildId, channel_id: GenericChannelId) -> String {
    if let Some(guild) = ctx.cache.guild(guild_id)
        && let Some(channel) = guild.channel(channel_id)
    {
        return match channel {
            GenericGuildChannelRef::Channel(GuildChannelRef::Viewable(gc)) => {
                gc.base.name.to_string()
            }
            GenericGuildChannelRef::Channel(GuildChannelRef::Obfuscated(_)) => {
                "nieznany".to_string()
            }
            GenericGuildChannelRef::Thread(thread) => thread.base.name.to_string(),
        };
    }
    "nieznany".to_string()
}

fn parse_channel(value: &str) -> Option<GenericChannelId> {
    value.trim().parse::<u64>().ok().map(GenericChannelId::new)
}

fn resolve_log_channel(
    settings: &Settings,
    first: &str,
    fallback: &str,
) -> Option<GenericChannelId> {
    for candidate in [
        first,
        fallback,
        settings.mod_log_channel.as_str(),
        settings.log_channel.as_str(),
    ] {
        if !candidate.trim().is_empty()
            && let Some(channel) = parse_channel(candidate)
        {
            return Some(channel);
        }
    }
    None
}

async fn resolve_executor(
    ctx: &Context,
    guild_id: GuildId,
    action: AuditAction,
    target_id: u64,
    window_ms: i64,
) -> Option<String> {
    let limit = serenity::nonmax::NonMaxU8::new(20);
    let logs = guild_id
        .audit_logs(&ctx.http, Some(action), None, None, None, limit)
        .await
        .ok()?;
    let now = Utc::now().timestamp_millis();
    let mut matches = Vec::new();
    for entry in logs.entries.iter() {
        let target = entry.target_id.map(|id| id.get()).unwrap_or(0);
        if target != target_id {
            continue;
        }
        let created = entry.id.created_at().unix_timestamp_millis();
        let age = now - created;
        if age >= 0 && age <= window_ms {
            matches.push(entry);
        }
    }
    if matches.len() != 1 {
        return None;
    }
    let entry = matches[0];
    let user_id = entry.user_id?;
    let user = logs.users.get(&user_id)?;
    Some(format!("{} (`{}`)", user.name, user.id))
}

async fn send_components(
    ctx: &Context,
    channel_id: GenericChannelId,
    panel: Panel,
) -> Result<Message, serenity::Error> {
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
    channel_id.send_message(&ctx.http, message).await
}

async fn send_log(
    ctx: &Context,
    channel_id: GenericChannelId,
    panel: Panel,
    kind: &str,
    dashboard_url: &str,
) {
    if let Err(err) = send_components(ctx, channel_id, panel.clone()).await {
        tracing::error!("[MessageLogs] Nie wyslano logu {kind}: {err}");
        let fallback = crate::ui::warn("Log bez załączników")
            .text("Nie udało się przesłać kopii plików. Pełny wpis jest dostępny w dashboardzie.")
            .row(action_row(vec![link_button(dashboard_url, "Dashboard")]));
        if let Err(err) = send_components(ctx, channel_id, fallback).await {
            tracing::error!("[MessageLogs] Nie wyslano logu {kind} bez plikow: {err}");
        }
    }
}

fn normalized_format(format: &str) -> &'static str {
    match format.to_ascii_lowercase().as_str() {
        "json" => "json",
        "html" => "html",
        _ => "txt",
    }
}

fn instant_text(millis: i64) -> String {
    chrono::DateTime::<Utc>::from_timestamp_millis(millis)
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true))
        .unwrap_or_else(|| millis.to_string())
}

pub(crate) fn transcript_bytes(rows: &[LogRow], format: &str) -> Vec<u8> {
    let format = normalized_format(format);
    if format == "json" {
        let array: Vec<Value> = rows
            .iter()
            .map(|row| {
                json!({
                    "id": row.message_id,
                    "authorId": row.author_id,
                    "author": row.author_name,
                    "content": row.content,
                    "createdAt": row.created_at,
                    "deletedAt": row.deleted_at,
                    "attachments": row.attachments,
                })
            })
            .collect();
        return serde_json::to_string(&array)
            .unwrap_or_else(|_| "[]".to_string())
            .into_bytes();
    }
    let mut out = String::new();
    if format == "html" {
        out.push_str(
            "<!doctype html><meta charset=\"utf-8\"><title>Transcript</title>\
             <style>body{font-family:sans-serif;max-width:900px;margin:auto}\
             .m{border-bottom:1px solid #ddd;padding:8px 0}</style>",
        );
    }
    for row in rows {
        let instant = instant_text(row.created_at);
        if format == "html" {
            out.push_str(&format!(
                "<div class=m><b>{}</b> <small>{}</small><pre>{}</pre></div>",
                escape_html(&row.author_name),
                instant,
                escape_html(&row.content)
            ));
        } else {
            out.push('[');
            out.push_str(&instant);
            out.push_str("] ");
            out.push_str(&row.author_name);
            out.push_str(": ");
            out.push_str(&row.content);
            out.push('\n');
        }
    }
    out.into_bytes()
}

#[cfg(windows)]
fn usable_space(path: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory_name: *const u16,
            free_bytes_available: *mut u64,
            total_bytes: *mut u64,
            total_free_bytes: *mut u64,
        ) -> i32;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 { free } else { 0 }
}

#[cfg(not(windows))]
fn usable_space(_path: &Path) -> u64 {
    0
}
