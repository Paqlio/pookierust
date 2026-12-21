use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

use crate::logs::snapshot::{AttachmentSnapshot, MessageSnapshot};

const MESSAGE_UPSERT: &str = r#"
INSERT INTO messages (
  message_id, guild_id, channel_id, thread_id, author_id, author_name,
  author_avatar, content, created_at, edited_at, attachments_json,
  attachment_count, embed_json, sticker_json, reply_message_id,
  reply_author, webhook_id, message_type, edit_count
) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
ON CONFLICT(message_id) DO UPDATE SET
  content=excluded.content,
  edited_at=excluded.edited_at,
  attachments_json=excluded.attachments_json,
  attachment_count=excluded.attachment_count,
  embed_json=excluded.embed_json,
  sticker_json=excluded.sticker_json,
  reply_message_id=excluded.reply_message_id,
  reply_author=excluded.reply_author,
  webhook_id=excluded.webhook_id,
  message_type=excluded.message_type,
  edit_count=MAX(messages.edit_count, excluded.edit_count)
"#;

const SCHEMA: &str = r#"
PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;
PRAGMA busy_timeout=5000;
PRAGMA wal_autocheckpoint=1000;
PRAGMA journal_size_limit=67108864;
PRAGMA temp_store=MEMORY;
CREATE TABLE IF NOT EXISTS messages (
  message_id TEXT PRIMARY KEY,
  guild_id TEXT NOT NULL,
  channel_id TEXT,
  thread_id TEXT,
  author_id TEXT,
  author_name TEXT,
  author_avatar TEXT,
  content TEXT,
  created_at INTEGER NOT NULL,
  edited_at INTEGER NOT NULL,
  deleted_at INTEGER NOT NULL DEFAULT 0,
  deleted_by TEXT,
  attachments_json TEXT,
  attachment_count INTEGER NOT NULL DEFAULT 0,
  embed_json TEXT,
  sticker_json TEXT,
  reply_message_id TEXT,
  reply_author TEXT,
  webhook_id TEXT,
  message_type TEXT,
  edit_count INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS message_versions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  message_id TEXT NOT NULL,
  guild_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  content TEXT,
  attachments_json TEXT,
  edited_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS message_attachments (
  guild_id TEXT NOT NULL,
  attachment_id TEXT NOT NULL,
  message_id TEXT NOT NULL,
  file_name TEXT,
  content_type TEXT,
  size INTEGER NOT NULL,
  width INTEGER NOT NULL,
  height INTEGER NOT NULL,
  url TEXT,
  spoiler INTEGER NOT NULL DEFAULT 0,
  storage_path TEXT,
  sha256 TEXT,
  status TEXT NOT NULL,
  error TEXT,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (guild_id, attachment_id)
);
CREATE TABLE IF NOT EXISTS message_log_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  guild_id TEXT NOT NULL,
  type TEXT NOT NULL,
  message_id TEXT,
  channel_id TEXT,
  actor_id TEXT,
  actor_name TEXT,
  created_at INTEGER NOT NULL,
  count INTEGER NOT NULL DEFAULT 1,
  payload TEXT
);
CREATE INDEX IF NOT EXISTS idx_messages_deleted
ON messages(guild_id, deleted_at DESC);
CREATE INDEX IF NOT EXISTS idx_messages_created
ON messages(guild_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_messages_channel
ON messages(guild_id, channel_id, deleted_at DESC);
CREATE INDEX IF NOT EXISTS idx_messages_author
ON messages(guild_id, author_id, deleted_at DESC);
CREATE INDEX IF NOT EXISTS idx_versions_message
ON message_versions(message_id, version);
CREATE INDEX IF NOT EXISTS idx_attachments_message
ON message_attachments(guild_id, message_id);
CREATE INDEX IF NOT EXISTS idx_attachments_sha
ON message_attachments(guild_id, sha256);
CREATE INDEX IF NOT EXISTS idx_events_created
ON message_log_events(guild_id, created_at DESC);
"#;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredMessage {
    pub snapshot: MessageSnapshot,
    pub deleted_at: i64,
    pub deleted_by: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRow {
    pub message_id: String,
    pub channel_id: String,
    pub author_id: String,
    pub author_name: String,
    pub author_avatar: String,
    pub content: String,
    pub created_at: i64,
    pub edited_at: i64,
    pub deleted_at: i64,
    pub deleted_by: Option<String>,
    pub attachments: i64,
    pub edit_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionRow {
    pub version: i32,
    pub content: String,
    pub attachments_json: String,
    pub edited_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRow {
    pub guild_id: String,
    pub message_id: String,
    pub attachment: AttachmentSnapshot,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub messages: i64,
    pub deleted: i64,
    pub attachments: i64,
    pub attachment_bytes: i64,
    pub events: i64,
}

pub struct MessageLogDatabase {
    file: PathBuf,
    connection: Mutex<Connection>,
}

impl MessageLogDatabase {
    pub fn new(file: impl Into<PathBuf>) -> Result<Self, String> {
        let file = file.into();
        if let Some(parent) = file.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("Nie mozna otworzyc bazy message-logs.db: {err}"))?;
        }
        let connection = Connection::open(&file)
            .map_err(|err| format!("Nie mozna otworzyc bazy message-logs.db: {err}"))?;
        connection
            .execute_batch(SCHEMA)
            .map_err(|err| format!("Nie mozna otworzyc bazy message-logs.db: {err}"))?;
        let version: i32 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap_or(0);
        if version == 0 {
            connection
                .execute_batch("PRAGMA user_version = 1;")
                .map_err(|err| format!("Nie mozna ustawic wersji schematu: {err}"))?;
        }
        Ok(Self {
            file,
            connection: Mutex::new(connection),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn wal_bytes(&self) -> i64 {
        let Some(name) = self.file.file_name().and_then(|name| name.to_str()) else {
            return 0;
        };
        let wal = self.file.with_file_name(format!("{name}-wal"));
        std::fs::metadata(wal)
            .map(|meta| meta.len() as i64)
            .unwrap_or(0)
    }

    pub fn save_message(&self, snapshot: &MessageSnapshot) -> rusqlite::Result<()> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(MESSAGE_UPSERT)?;
        bind_and_execute_message(&mut statement, snapshot)
    }

    pub fn save_messages(&self, snapshots: &[MessageSnapshot]) -> rusqlite::Result<i64> {
        if snapshots.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock();
        let transaction = conn.transaction()?;
        {
            let mut statement = transaction.prepare_cached(MESSAGE_UPSERT)?;
            for snapshot in snapshots {
                bind_and_execute_message(&mut statement, snapshot)?;
            }
        }
        transaction.commit()?;
        Ok(snapshots.len() as i64)
    }

    pub fn find_message(
        &self,
        guild_id: &str,
        message_id: &str,
    ) -> rusqlite::Result<Option<StoredMessage>> {
        let conn = self.lock();
        let mut statement =
            conn.prepare_cached("SELECT * FROM messages WHERE guild_id=? AND message_id=?")?;
        let mut rows = statement.query(params![guild_id, message_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(read_stored(row)?)),
            None => Ok(None),
        }
    }

    pub fn mark_deleted(
        &self,
        guild_id: &str,
        message_id: &str,
        deleted_at: i64,
        deleted_by: Option<&str>,
    ) -> rusqlite::Result<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE messages SET deleted_at=?, deleted_by=? WHERE guild_id=? AND message_id=?",
            params![deleted_at, deleted_by, guild_id, message_id],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_version(
        &self,
        guild_id: &str,
        message_id: &str,
        version: i32,
        content: &str,
        attachments_json: &str,
        edited_at: i64,
        max_versions: i32,
    ) -> rusqlite::Result<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO message_versions(message_id, guild_id, version, content, attachments_json, edited_at) VALUES (?,?,?,?,?,?)",
            params![
                message_id,
                guild_id,
                version,
                content,
                attachments_json,
                edited_at
            ],
        )?;
        conn.execute(
            "DELETE FROM message_versions WHERE message_id=? AND version <= (
               SELECT MAX(version) - ? FROM message_versions WHERE message_id=?
             )",
            params![message_id, max_versions.max(1), message_id],
        )?;
        Ok(())
    }

    pub fn versions(&self, guild_id: &str, message_id: &str) -> rusqlite::Result<Vec<VersionRow>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT version, content, attachments_json, edited_at FROM message_versions \
             WHERE guild_id=? AND message_id=? ORDER BY version",
        )?;
        let mut rows = statement.query(params![guild_id, message_id])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(VersionRow {
                version: row.get::<_, Option<i64>>("version")?.unwrap_or(0) as i32,
                content: optional_string(row, "content")?,
                attachments_json: optional_string(row, "attachments_json")?,
                edited_at: row.get::<_, Option<i64>>("edited_at")?.unwrap_or(0),
            });
        }
        Ok(result)
    }

    pub fn save_attachment(
        &self,
        guild_id: &str,
        message_id: &str,
        attachment: &AttachmentSnapshot,
    ) -> rusqlite::Result<()> {
        let conn = self.lock();
        let now = chrono::Utc::now().timestamp_millis();
        let width = attachment.width as i64;
        let height = attachment.height as i64;
        let spoiler = if attachment.spoiler { 1_i64 } else { 0_i64 };
        let content_type = non_empty(&attachment.content_type);
        let storage_path = non_empty(&attachment.storage_path);
        let sha256 = non_empty(&attachment.sha256);
        let error = non_empty(&attachment.error);
        conn.execute(
            r#"
            INSERT INTO message_attachments (
              guild_id, attachment_id, message_id, file_name, content_type, size,
              width, height, url, spoiler, storage_path, sha256, status, error,
              created_at
            ) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
            ON CONFLICT(guild_id, attachment_id) DO UPDATE SET
              storage_path=excluded.storage_path, sha256=excluded.sha256,
              status=excluded.status, error=excluded.error,
              size=excluded.size, width=excluded.width, height=excluded.height
            "#,
            params![
                guild_id,
                attachment.attachment_id,
                message_id,
                attachment.file_name,
                content_type,
                attachment.size,
                width,
                height,
                attachment.url,
                spoiler,
                storage_path,
                sha256,
                attachment.status,
                error,
                now
            ],
        )?;
        Ok(())
    }

    pub fn attachments(
        &self,
        guild_id: &str,
        message_id: &str,
    ) -> rusqlite::Result<Vec<AttachmentRow>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT * FROM message_attachments WHERE guild_id=? AND message_id=?",
        )?;
        let mut rows = statement.query(params![guild_id, message_id])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(AttachmentRow {
                guild_id: optional_string(row, "guild_id")?,
                message_id: optional_string(row, "message_id")?,
                attachment: read_attachment(row)?,
            });
        }
        Ok(result)
    }

    pub fn find_stored_path_by_sha(
        &self,
        guild_id: &str,
        sha256: &str,
    ) -> rusqlite::Result<Option<String>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT storage_path FROM message_attachments \
             WHERE guild_id=? AND sha256=? AND status='stored' \
               AND storage_path IS NOT NULL LIMIT 1",
        )?;
        let mut rows = statement.query(params![guild_id, sha256])?;
        match rows.next()? {
            Some(row) => Ok(row.get::<_, Option<String>>(0)?),
            None => Ok(None),
        }
    }

    pub fn find_attachment(
        &self,
        guild_id: &str,
        attachment_id: &str,
    ) -> rusqlite::Result<Option<AttachmentRow>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT * FROM message_attachments WHERE guild_id=? AND attachment_id=?",
        )?;
        let mut rows = statement.query(params![guild_id, attachment_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(AttachmentRow {
                guild_id: optional_string(row, "guild_id")?,
                message_id: optional_string(row, "message_id")?,
                attachment: read_attachment(row)?,
            })),
            None => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn list(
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
    ) -> rusqlite::Result<Vec<LogRow>> {
        let conn = self.lock();
        let mut sql = String::from(
            "SELECT message_id, channel_id, author_id, author_name, author_avatar, \
             content, created_at, edited_at, deleted_at, deleted_by, \
             attachment_count, edit_count FROM messages WHERE guild_id=?",
        );
        let mut args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(guild_id.to_string())];
        if kind == Some("edit") {
            sql.push_str(" AND edit_count>0");
        } else {
            sql.push_str(" AND deleted_at>0");
        }
        if let Some(search) = search.filter(|value| !value.trim().is_empty()) {
            sql.push_str(" AND content LIKE ?");
            args.push(rusqlite::types::Value::Text(format!("%{search}%")));
        }
        if let Some(author_id) = author_id.filter(|value| !value.trim().is_empty()) {
            sql.push_str(" AND author_id=?");
            args.push(rusqlite::types::Value::Text(author_id.to_string()));
        }
        if let Some(channel_id) = channel_id.filter(|value| !value.trim().is_empty()) {
            sql.push_str(" AND channel_id=?");
            args.push(rusqlite::types::Value::Text(channel_id.to_string()));
        }
        if from > 0 {
            sql.push_str(" AND deleted_at>=?");
            args.push(rusqlite::types::Value::Integer(from));
        }
        if to > 0 {
            sql.push_str(" AND deleted_at<=?");
            args.push(rusqlite::types::Value::Integer(to));
        }
        if attachments_only {
            sql.push_str(" AND attachment_count>0");
        }
        sql.push_str(" ORDER BY deleted_at DESC LIMIT ? OFFSET ?");
        args.push(rusqlite::types::Value::Integer(
            per_page.clamp(1, 5000) as i64
        ));
        let offset = ((page.max(1) as i64) - 1) * (per_page as i64);
        args.push(rusqlite::types::Value::Integer(offset.max(0)));

        let mut statement = conn.prepare_cached(&sql)?;
        let mut rows = statement.query(rusqlite::params_from_iter(args))?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(read_log_row(row)?);
        }
        Ok(result)
    }

    pub fn range(
        &self,
        guild_id: &str,
        channel_id: &str,
        from: i64,
        to: i64,
        limit: i32,
    ) -> rusqlite::Result<Vec<LogRow>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT message_id, channel_id, author_id, author_name, author_avatar, \
             content, created_at, edited_at, deleted_at, deleted_by, \
             attachment_count, edit_count FROM messages \
             WHERE guild_id=? AND channel_id=? AND deleted_at BETWEEN ? AND ? \
             ORDER BY created_at ASC LIMIT ?",
        )?;
        let limit = limit.clamp(1, 500) as i64;
        let mut rows = statement.query(params![guild_id, channel_id, from, to, limit])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(read_log_row(row)?);
        }
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn count(
        &self,
        guild_id: &str,
        search: Option<&str>,
        author_id: Option<&str>,
        channel_id: Option<&str>,
        kind: Option<&str>,
        from: i64,
        to: i64,
        attachments_only: bool,
    ) -> rusqlite::Result<i64> {
        let conn = self.lock();
        let mut sql = String::from("SELECT COUNT(*) FROM messages WHERE guild_id=?");
        let mut args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(guild_id.to_string())];
        if kind == Some("edit") {
            sql.push_str(" AND edit_count>0");
        } else {
            sql.push_str(" AND deleted_at>0");
        }
        if let Some(search) = search.filter(|value| !value.trim().is_empty()) {
            sql.push_str(" AND content LIKE ?");
            args.push(rusqlite::types::Value::Text(format!("%{search}%")));
        }
        if let Some(author_id) = author_id.filter(|value| !value.trim().is_empty()) {
            sql.push_str(" AND author_id=?");
            args.push(rusqlite::types::Value::Text(author_id.to_string()));
        }
        if let Some(channel_id) = channel_id.filter(|value| !value.trim().is_empty()) {
            sql.push_str(" AND channel_id=?");
            args.push(rusqlite::types::Value::Text(channel_id.to_string()));
        }
        if from > 0 {
            sql.push_str(" AND deleted_at>=?");
            args.push(rusqlite::types::Value::Integer(from));
        }
        if to > 0 {
            sql.push_str(" AND deleted_at<=?");
            args.push(rusqlite::types::Value::Integer(to));
        }
        if attachments_only {
            sql.push_str(" AND attachment_count>0");
        }
        let mut statement = conn.prepare_cached(&sql)?;
        let mut rows = statement.query(rusqlite::params_from_iter(args))?;
        Ok(rows
            .next()?
            .map(|row| row.get::<_, i64>(0))
            .transpose()?
            .unwrap_or(0))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_event(
        &self,
        guild_id: &str,
        kind: &str,
        message_id: Option<&str>,
        channel_id: Option<&str>,
        actor_id: Option<&str>,
        actor_name: Option<&str>,
        created_at: i64,
        count: i64,
        payload: Option<&str>,
    ) -> rusqlite::Result<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO message_log_events(guild_id, type, message_id, channel_id, \
             actor_id, actor_name, created_at, count, payload) VALUES (?,?,?,?,?,?,?,?,?)",
            params![
                guild_id, kind, message_id, channel_id, actor_id, actor_name, created_at, count,
                payload
            ],
        )?;
        Ok(())
    }

    pub fn stats(&self, guild_id: &str) -> rusqlite::Result<Stats> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT \
               (SELECT COUNT(*) FROM messages WHERE guild_id=?), \
               (SELECT COUNT(*) FROM messages WHERE guild_id=? AND deleted_at>0), \
               (SELECT COUNT(*) FROM message_attachments WHERE guild_id=?), \
               (SELECT COALESCE(SUM(size),0) FROM message_attachments \
                  WHERE guild_id=? AND status='stored'), \
               (SELECT COUNT(*) FROM message_log_events WHERE guild_id=?)",
        )?;
        let mut rows =
            statement.query(params![guild_id, guild_id, guild_id, guild_id, guild_id])?;
        match rows.next()? {
            Some(row) => Ok(Stats {
                messages: row.get(0)?,
                deleted: row.get(1)?,
                attachments: row.get(2)?,
                attachment_bytes: row.get(3)?,
                events: row.get(4)?,
            }),
            None => Ok(Stats::default()),
        }
    }

    pub fn total_attachment_bytes(&self) -> rusqlite::Result<i64> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT COALESCE(SUM(size),0) FROM message_attachments WHERE status='stored'",
        )?;
        let mut rows = statement.query([])?;
        Ok(rows
            .next()?
            .map(|row| row.get::<_, i64>(0))
            .transpose()?
            .unwrap_or(0))
    }

    pub fn attachment_paths_for_message(
        &self,
        guild_id: &str,
        message_id: &str,
    ) -> rusqlite::Result<Vec<String>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT storage_path FROM message_attachments \
             WHERE guild_id=? AND message_id=? AND storage_path IS NOT NULL",
        )?;
        let mut rows = statement.query(params![guild_id, message_id])?;
        let mut paths = Vec::new();
        while let Some(row) = rows.next()? {
            if let Some(path) = row.get::<_, Option<String>>(0)? {
                paths.push(path);
            }
        }
        Ok(paths)
    }

    pub fn expired_attachments(&self, before: i64) -> rusqlite::Result<Vec<AttachmentRow>> {
        let conn = self.lock();
        let mut statement =
            conn.prepare_cached("SELECT * FROM message_attachments WHERE created_at<?")?;
        let mut rows = statement.query(params![before])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(AttachmentRow {
                guild_id: optional_string(row, "guild_id")?,
                message_id: optional_string(row, "message_id")?,
                attachment: read_attachment(row)?,
            });
        }
        Ok(result)
    }

    pub fn message_ids_before(&self, guild_id: &str, before: i64) -> rusqlite::Result<Vec<String>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT message_id FROM messages WHERE guild_id=? AND deleted_at>0 AND deleted_at<?",
        )?;
        let mut rows = statement.query(params![guild_id, before])?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next()? {
            if let Some(id) = row.get::<_, Option<String>>(0)? {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub fn delete_messages_before(&self, guild_id: &str, before: i64) -> rusqlite::Result<i64> {
        let ids = self.message_ids_before(guild_id, before)?;
        for id in &ids {
            self.purge_message(guild_id, id)?;
        }
        Ok(ids.len() as i64)
    }

    pub fn count_path_references(&self, storage_path: &str) -> rusqlite::Result<i64> {
        let conn = self.lock();
        let mut statement =
            conn.prepare_cached("SELECT COUNT(*) FROM message_attachments WHERE storage_path=?")?;
        let mut rows = statement.query(params![storage_path])?;
        Ok(rows
            .next()?
            .map(|row| row.get::<_, i64>(0))
            .transpose()?
            .unwrap_or(0))
    }

    pub fn delete_attachment(&self, guild_id: &str, attachment_id: &str) -> rusqlite::Result<()> {
        let conn = self.lock();
        conn.execute(
            "DELETE FROM message_attachments WHERE guild_id=? AND attachment_id=?",
            params![guild_id, attachment_id],
        )?;
        Ok(())
    }

    pub fn purge_message(&self, guild_id: &str, message_id: &str) -> rusqlite::Result<()> {
        let conn = self.lock();
        for sql in [
            "DELETE FROM messages WHERE guild_id=? AND message_id=?",
            "DELETE FROM message_versions WHERE guild_id=? AND message_id=?",
            "DELETE FROM message_attachments WHERE guild_id=? AND message_id=?",
        ] {
            conn.execute(sql, params![guild_id, message_id])?;
        }
        Ok(())
    }

    pub fn purge_guild(&self, guild_id: &str) -> rusqlite::Result<()> {
        let conn = self.lock();
        for table in [
            "messages",
            "message_versions",
            "message_attachments",
            "message_log_events",
        ] {
            conn.execute(
                &format!("DELETE FROM {table} WHERE guild_id=?"),
                params![guild_id],
            )?;
        }
        Ok(())
    }

    pub fn guild_ids(&self) -> rusqlite::Result<Vec<String>> {
        let conn = self.lock();
        let mut statement = conn.prepare_cached(
            "SELECT DISTINCT guild_id FROM messages \
             UNION SELECT DISTINCT guild_id FROM message_attachments \
             UNION SELECT DISTINCT guild_id FROM message_log_events",
        )?;
        let mut rows = statement.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            if let Some(id) = row.get::<_, Option<String>>(0)? {
                result.push(id);
            }
        }
        Ok(result)
    }

    pub fn checkpoint(&self) {
        let conn = self.lock();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
    }

    pub fn close(&self) {
        self.checkpoint();
    }
}

fn bind_and_execute_message(
    statement: &mut rusqlite::Statement<'_>,
    snapshot: &MessageSnapshot,
) -> rusqlite::Result<()> {
    let attachments_json =
        serde_json::to_string(&snapshot.attachments).unwrap_or_else(|_| "[]".to_string());
    let attachment_count = snapshot.attachments.len() as i64;
    let edit_count = snapshot.edit_count as i64;
    statement.execute(params![
        snapshot.message_id,
        snapshot.guild_id,
        snapshot.channel_id,
        snapshot.thread_id,
        snapshot.author_id,
        snapshot.author_name,
        snapshot.author_avatar,
        snapshot.content,
        snapshot.created_at,
        snapshot.edited_at,
        attachments_json,
        attachment_count,
        snapshot.embed_json,
        snapshot.sticker_json,
        snapshot.reply_message_id,
        snapshot.reply_author,
        snapshot.webhook_id,
        snapshot.message_type,
        edit_count
    ])?;
    Ok(())
}

fn non_empty(value: &str) -> Option<&str> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}

fn optional_string(row: &Row<'_>, column: &str) -> rusqlite::Result<String> {
    Ok(row.get::<_, Option<String>>(column)?.unwrap_or_default())
}

fn read_stored(row: &Row<'_>) -> rusqlite::Result<StoredMessage> {
    let attachments_json = row.get::<_, Option<String>>("attachments_json")?;
    let attachments = match attachments_json {
        Some(text) if !text.trim().is_empty() => {
            serde_json::from_str::<Vec<AttachmentSnapshot>>(&text).unwrap_or_default()
        }
        _ => Vec::new(),
    };
    let snapshot = MessageSnapshot {
        message_id: optional_string(row, "message_id")?,
        guild_id: optional_string(row, "guild_id")?,
        channel_id: optional_string(row, "channel_id")?,
        thread_id: optional_string(row, "thread_id")?,
        author_id: optional_string(row, "author_id")?,
        author_name: optional_string(row, "author_name")?,
        author_avatar: optional_string(row, "author_avatar")?,
        content: optional_string(row, "content")?,
        created_at: row.get::<_, Option<i64>>("created_at")?.unwrap_or(0),
        edited_at: row.get::<_, Option<i64>>("edited_at")?.unwrap_or(0),
        attachments,
        embed_json: optional_string(row, "embed_json")?,
        sticker_json: optional_string(row, "sticker_json")?,
        reply_message_id: optional_string(row, "reply_message_id")?,
        reply_author: optional_string(row, "reply_author")?,
        webhook_id: optional_string(row, "webhook_id")?,
        message_type: optional_string(row, "message_type")?,
        edit_count: row.get::<_, Option<i64>>("edit_count")?.unwrap_or(0) as i32,
    };
    Ok(StoredMessage {
        snapshot,
        deleted_at: row.get::<_, Option<i64>>("deleted_at")?.unwrap_or(0),
        deleted_by: row.get::<_, Option<String>>("deleted_by")?,
    })
}

fn read_attachment(row: &Row<'_>) -> rusqlite::Result<AttachmentSnapshot> {
    Ok(AttachmentSnapshot {
        attachment_id: optional_string(row, "attachment_id")?,
        file_name: optional_string(row, "file_name")?,
        content_type: optional_string(row, "content_type")?,
        size: row.get::<_, Option<i64>>("size")?.unwrap_or(0),
        width: row.get::<_, Option<i64>>("width")?.unwrap_or(0) as i32,
        height: row.get::<_, Option<i64>>("height")?.unwrap_or(0) as i32,
        url: optional_string(row, "url")?,
        spoiler: row.get::<_, Option<i64>>("spoiler")?.unwrap_or(0) != 0,
        storage_path: optional_string(row, "storage_path")?,
        sha256: optional_string(row, "sha256")?,
        status: optional_string(row, "status")?,
        error: optional_string(row, "error")?,
    })
}

fn read_log_row(row: &Row<'_>) -> rusqlite::Result<LogRow> {
    Ok(LogRow {
        message_id: optional_string(row, "message_id")?,
        channel_id: optional_string(row, "channel_id")?,
        author_id: optional_string(row, "author_id")?,
        author_name: optional_string(row, "author_name")?,
        author_avatar: optional_string(row, "author_avatar")?,
        content: optional_string(row, "content")?,
        created_at: row.get::<_, Option<i64>>("created_at")?.unwrap_or(0),
        edited_at: row.get::<_, Option<i64>>("edited_at")?.unwrap_or(0),
        deleted_at: row.get::<_, Option<i64>>("deleted_at")?.unwrap_or(0),
        deleted_by: row.get::<_, Option<String>>("deleted_by")?,
        attachments: row.get::<_, Option<i64>>("attachment_count")?.unwrap_or(0),
        edit_count: row.get::<_, Option<i64>>("edit_count")?.unwrap_or(0),
    })
}
