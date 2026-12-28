//! Local SQLite persistence layer and content-addressed attachment storage.

pub mod attachments;
pub mod migrations;

use std::path::{Path, PathBuf};

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::app_paths::AppPaths;
use crate::error::{Result, SecondBrainError};

pub use self::attachments::BlobRef;

/// A stored knowledge item.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source_url: Option<String>,
    pub kind: String,
    pub category_id: Option<String>,
    pub category_confidence: Option<f64>,
    pub created_at: String,
    pub updated_at: String,
}

/// Fields required to create a new [`Item`].
#[derive(Debug, Clone, PartialEq)]
pub struct NewItem {
    pub title: String,
    pub body: String,
    pub source_url: Option<String>,
    pub kind: String,
    pub category_id: Option<String>,
    pub category_confidence: Option<f64>,
}

/// Partial update patch for an existing [`Item`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateItem {
    pub title: Option<String>,
    pub body: Option<String>,
    pub source_url: Option<Option<String>>,
    pub kind: Option<String>,
    pub category_id: Option<Option<String>>,
    pub category_confidence: Option<Option<f64>>,
}

/// Metadata record for a file attachment linked to an [`Item`].
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub id: String,
    pub item_id: String,
    pub original_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub extracted_text: Option<String>,
    pub created_at: String,
}

/// Handle to the local SQLite database and content-addressed attachment store.
pub struct Store {
    conn: Connection,
    paths: AppPaths,
}

impl Store {
    /// Opens (or creates) the local store at `paths`, configures SQLite PRAGMAs,
    /// and applies pending schema migrations atomically.
    pub fn open(paths: &AppPaths) -> Result<Self> {
        paths.ensure_dirs()?;
        let mut conn = Connection::open(paths.database_path())?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;",
        )?;
        migrations::apply_migrations(&mut conn)?;
        Ok(Self {
            conn,
            paths: paths.clone(),
        })
    }

    /// Returns the resolved [`AppPaths`] backing this store.
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    /// Returns the latest applied migration version, or `0` if none have been applied.
    pub fn schema_version(&self) -> Result<i64> {
        let versions = migrations::applied_versions(&self.conn)?;
        Ok(versions.into_iter().max().unwrap_or(0))
    }

    /// Returns the active SQLite `journal_mode` pragma value, lowercased.
    pub fn journal_mode(&self) -> Result<String> {
        let mode: String = self
            .conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        Ok(mode.to_ascii_lowercase())
    }

    /// Returns whether SQLite `foreign_keys` enforcement is enabled.
    pub fn foreign_keys_enabled(&self) -> Result<bool> {
        let enabled: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
        Ok(enabled != 0)
    }

    /// Inserts a new item into the local store and returns it.
    pub fn create_item(&self, new: NewItem) -> Result<Item> {
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO items (id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                new.title,
                new.body,
                new.source_url,
                new.kind,
                new.category_id,
                new.category_confidence,
                now,
                now
            ],
        )?;
        Ok(Item {
            id,
            title: new.title,
            body: new.body,
            source_url: new.source_url,
            kind: new.kind,
            category_id: new.category_id,
            category_confidence: new.category_confidence,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Fetches a single item by ID, returning [`SecondBrainError::NotFound`] if missing.
    pub fn get_item(&self, id: &str) -> Result<Item> {
        self.conn
            .query_row(
                "SELECT id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at
                 FROM items WHERE id = ?1",
                params![id],
                row_to_item,
            )
            .optional()?
            .ok_or_else(|| SecondBrainError::NotFound(format!("item {id}")))
    }

    /// Lists items ordered by `created_at DESC, id ASC` with pagination.
    pub fn list_items(&self, limit: usize, offset: usize) -> Result<Vec<Item>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at
             FROM items
             ORDER BY created_at DESC, id ASC
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit, offset], row_to_item)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    /// Applies partial updates to an item, refreshing `updated_at`.
    pub fn update_item(&self, id: &str, patch: UpdateItem) -> Result<Item> {
        let mut item = self.get_item(id)?;

        if let Some(title) = patch.title {
            item.title = title;
        }
        if let Some(body) = patch.body {
            item.body = body;
        }
        if let Some(source_url) = patch.source_url {
            item.source_url = source_url;
        }
        if let Some(kind) = patch.kind {
            item.kind = kind;
        }
        if let Some(category_id) = patch.category_id {
            item.category_id = category_id;
        }
        if let Some(category_confidence) = patch.category_confidence {
            item.category_confidence = category_confidence;
        }
        item.updated_at = now_rfc3339();

        self.conn.execute(
            "UPDATE items
             SET title = ?1, body = ?2, source_url = ?3, kind = ?4, category_id = ?5, category_confidence = ?6, updated_at = ?7
             WHERE id = ?8",
            params![
                item.title,
                item.body,
                item.source_url,
                item.kind,
                item.category_id,
                item.category_confidence,
                item.updated_at,
                item.id
            ],
        )?;
        Ok(item)
    }

    /// Deletes an item by ID, cascading dependent database rows.
    ///
    /// Never deletes content-addressed blob files on disk.
    pub fn delete_item(&self, id: &str) -> Result<()> {
        let changed = self
            .conn
            .execute("DELETE FROM items WHERE id = ?1", params![id])?;
        if changed == 0 {
            return Err(SecondBrainError::NotFound(format!("item {id}")));
        }
        Ok(())
    }

    /// Computes the validated content-addressed blob path for a lowercase SHA-256 hex digest.
    pub fn get_blob_path(&self, sha256: &str) -> Result<PathBuf> {
        attachments::blob_path_for(&self.paths.attachments_dir(), sha256)
    }

    /// Copies `source_path` into the content-addressed attachment store and records metadata
    /// linked to `item_id`. The original file is never moved, renamed, or modified.
    pub fn attach_file_copy(
        &self,
        item_id: &str,
        source_path: &Path,
        mime_type: &str,
    ) -> Result<Attachment> {
        // Ensure target item exists before copying bytes.
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE id = ?1)",
            params![item_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(SecondBrainError::NotFound(format!("item {item_id}")));
        }

        let original_name = source_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                SecondBrainError::InvalidPath(
                    "source path must have a valid UTF-8 file name".to_string(),
                )
            })?
            .to_string();

        let blob = attachments::copy_to_content_addressed_store(
            &self.paths.attachments_dir(),
            source_path,
        )?;

        let id = Uuid::new_v4().to_string();
        let created_at = now_rfc3339();
        let size_bytes_i64 = i64::try_from(blob.size_bytes).map_err(|_| {
            SecondBrainError::InvalidPath("attachment exceeds supported size limit".to_string())
        })?;

        self.conn.execute(
            "INSERT INTO attachments (id, item_id, original_name, mime_type, size_bytes, sha256, extracted_text, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7)",
            params![
                id,
                item_id,
                original_name,
                mime_type,
                size_bytes_i64,
                blob.sha256,
                created_at
            ],
        )?;

        Ok(Attachment {
            id,
            item_id: item_id.to_string(),
            original_name,
            mime_type: mime_type.to_string(),
            size_bytes: blob.size_bytes,
            sha256: blob.sha256,
            extracted_text: None,
            created_at,
        })
    }

    /// Lists all attachments belonging to `item_id` ordered by `created_at ASC, id ASC`.
    pub fn list_attachments_for_item(&self, item_id: &str) -> Result<Vec<Attachment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, original_name, mime_type, size_bytes, sha256, extracted_text, created_at
             FROM attachments
             WHERE item_id = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![item_id], row_to_attachment)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Deletes only the attachment database row and returns it.
    ///
    /// Never deletes the underlying content-addressed blob file on disk.
    pub fn delete_attachment_record(&self, attachment_id: &str) -> Result<Attachment> {
        let attachment = self
            .conn
            .query_row(
                "SELECT id, item_id, original_name, mime_type, size_bytes, sha256, extracted_text, created_at
                 FROM attachments WHERE id = ?1",
                params![attachment_id],
                row_to_attachment,
            )
            .optional()?
            .ok_or_else(|| SecondBrainError::NotFound(format!("attachment {attachment_id}")))?;

        self.conn.execute(
            "DELETE FROM attachments WHERE id = ?1",
            params![attachment_id],
        )?;
        Ok(attachment)
    }

    /// Removes a blob file on disk only when `confirm` is `true` and zero rows in
    /// `attachments` reference `sha256`.
    pub fn remove_unreferenced_blob(&self, sha256: &str, confirm: bool) -> Result<bool> {
        let blob_path = self.get_blob_path(sha256)?;
        if !confirm {
            return Ok(false);
        }

        let ref_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM attachments WHERE sha256 = ?1",
            params![sha256],
            |row| row.get(0),
        )?;
        if ref_count > 0 {
            return Ok(false);
        }

        attachments::remove_blob_file(&blob_path)
    }
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get(0)?,
        title: row.get(1)?,
        body: row.get(2)?,
        source_url: row.get(3)?,
        kind: row.get(4)?,
        category_id: row.get(5)?,
        category_confidence: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn row_to_attachment(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    let size_bytes_i64: i64 = row.get(4)?;
    let size_bytes = u64::try_from(size_bytes_i64).unwrap_or(0);
    Ok(Attachment {
        id: row.get(0)?,
        item_id: row.get(1)?,
        original_name: row.get(2)?,
        mime_type: row.get(3)?,
        size_bytes,
        sha256: row.get(5)?,
        extracted_text: row.get(6)?,
        created_at: row.get(7)?,
    })
}
