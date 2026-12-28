//! Local SQLite persistence layer and content-addressed attachment storage.

pub mod attachments;
pub mod migrations;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::app_paths::AppPaths;
use crate::config::CategorySpec;
use crate::error::{Result, SecondBrainError};
use crate::reminders::{effective_due_at, normalize_rfc3339_utc, DueNotification, Reminder};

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
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// A stored category synced from `categories.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub description: String,
    pub examples: Vec<String>,
    pub color: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A learned classification preference signal from user corrections.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassificationPreference {
    pub id: String,
    pub signal: String,
    pub category_id: String,
    pub weight: f64,
    pub created_at: String,
    pub updated_at: String,
}

/// An indexed text chunk derived from an item or attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub id: String,
    pub item_id: String,
    pub attachment_id: Option<String>,
    pub chunk_index: usize,
    pub content: String,
}

/// A stored embedding vector joined with its owning chunk text.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEmbedding {
    pub chunk_id: String,
    pub item_id: String,
    pub model: String,
    pub dim: usize,
    pub vector: Vec<f32>,
    pub content: String,
}

/// Structured booking, ticket, or receipt fields linked to an [`Item`].
#[derive(Debug, Clone, PartialEq)]
pub struct BookingFields {
    pub id: String,
    pub item_id: String,
    pub booking_type: Option<String>,
    pub vendor: Option<String>,
    pub reference_code: Option<String>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub travel_date: Option<String>,
    pub location: Option<String>,
    pub amount_cents: Option<i64>,
    pub currency: Option<String>,
    pub raw_confidence: Option<f64>,
    pub user_verified: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Partial patch for creating or updating [`BookingFields`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BookingFieldsPatch {
    pub booking_type: Option<String>,
    pub vendor: Option<String>,
    pub reference_code: Option<String>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub travel_date: Option<String>,
    pub location: Option<String>,
    pub amount_cents: Option<i64>,
    pub currency: Option<String>,
    pub raw_confidence: Option<f64>,
}

/// Encodes a slice of `f32` values into little-endian bytes.
pub fn encode_f32_le(values: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Decodes little-endian bytes into a `Vec<f32>`, rejecting lengths not divisible by 4.
pub fn decode_f32_le(bytes: &[u8]) -> Result<Vec<f32>> {
    if !bytes.len().is_multiple_of(4) {
        return Err(SecondBrainError::InvalidPath(format!(
            "embedding blob length {} is not divisible by 4",
            bytes.len()
        )));
    }
    let mut out = Vec::with_capacity(bytes.len() / 4);
    for &chunk in bytes.as_chunks::<4>().0 {
        out.push(f32::from_le_bytes(chunk));
    }
    Ok(out)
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

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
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
    /// Requires `confirm = true`. Never deletes the underlying content-addressed blob file on disk.
    pub fn delete_attachment_record(&self, attachment_id: &str, confirm: bool) -> Result<Attachment> {
        if !confirm {
            return Err(SecondBrainError::Config(
                "deletion requires explicit confirmation".to_string(),
            ));
        }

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

    /// Syncs `specs` into the `categories` table, preserving existing IDs when names
    /// match case-insensitively and never deleting existing categories omitted from `specs`.
    pub fn sync_categories(&self, specs: &[CategorySpec]) -> Result<Vec<Category>> {
        let existing = self.list_categories()?;
        let now = now_rfc3339();

        for spec in specs {
            let trimmed_name = spec.name.trim();
            let trimmed_desc = spec.description.trim();
            let examples_json = serde_json::to_string(&spec.examples)
                .map_err(|err| SecondBrainError::Config(format!("failed to serialize examples: {err}")))?;

            if let Some(found) = existing
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(trimmed_name))
            {
                self.conn.execute(
                    "UPDATE categories
                     SET name = ?1, description = ?2, examples_json = ?3, color = ?4, updated_at = ?5
                     WHERE id = ?6",
                    params![
                        trimmed_name,
                        trimmed_desc,
                        examples_json,
                        spec.color,
                        now,
                        found.id
                    ],
                )?;
            } else {
                let id = Uuid::new_v4().to_string();
                self.conn.execute(
                    "INSERT INTO categories (id, name, description, examples_json, color, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        id,
                        trimmed_name,
                        trimmed_desc,
                        examples_json,
                        spec.color,
                        now,
                        now
                    ],
                )?;
            }
        }

        self.list_categories()
    }

    /// Lists all categories ordered by `name ASC`.
    pub fn list_categories(&self) -> Result<Vec<Category>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, examples_json, color, created_at, updated_at
             FROM categories
             ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], row_to_category)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Fetches a single category by ID, returning [`SecondBrainError::NotFound`] if missing.
    pub fn get_category(&self, id: &str) -> Result<Category> {
        self.conn
            .query_row(
                "SELECT id, name, description, examples_json, color, created_at, updated_at
                 FROM categories WHERE id = ?1",
                params![id],
                row_to_category,
            )
            .optional()?
            .ok_or_else(|| SecondBrainError::NotFound(format!("category {id}")))
    }

    /// Lists all stored classification preferences ordered by `weight DESC, signal ASC`.
    pub fn list_classification_preferences(&self) -> Result<Vec<ClassificationPreference>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, signal, category_id, weight, created_at, updated_at
             FROM classification_preferences
             ORDER BY weight DESC, signal ASC",
        )?;
        let rows = stmt.query_map([], row_to_preference)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Reassigns an item's category with confidence `1.0` and records or increments
    /// the deterministic preference signal for `(signal, new_category_id)`.
    pub fn correct_item_category(
        &self,
        item_id: &str,
        new_category_id: &str,
    ) -> Result<(Item, ClassificationPreference)> {
        let _existing_item = self.get_item(item_id)?;
        let _category = self.get_category(new_category_id)?;

        let updated_item = self.update_item(
            item_id,
            UpdateItem {
                category_id: Some(Some(new_category_id.to_string())),
                category_confidence: Some(Some(1.0)),
                ..Default::default()
            },
        )?;

        let signal = derive_preference_signal(&updated_item);
        let now = now_rfc3339();

        let existing_pref = self
            .conn
            .query_row(
                "SELECT id, signal, category_id, weight, created_at, updated_at
                 FROM classification_preferences
                 WHERE signal = ?1 AND category_id = ?2",
                params![signal, new_category_id],
                row_to_preference,
            )
            .optional()?;

        let pref = if let Some(mut pref) = existing_pref {
            pref.weight += 1.0;
            pref.updated_at = now;
            self.conn.execute(
                "UPDATE classification_preferences
                 SET weight = ?1, updated_at = ?2
                 WHERE id = ?3",
                params![pref.weight, pref.updated_at, pref.id],
            )?;
            pref
        } else {
            let id = Uuid::new_v4().to_string();
            let pref = ClassificationPreference {
                id,
                signal,
                category_id: new_category_id.to_string(),
                weight: 1.0,
                created_at: now.clone(),
                updated_at: now,
            };
            self.conn.execute(
                "INSERT INTO classification_preferences (id, signal, category_id, weight, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    pref.id,
                    pref.signal,
                    pref.category_id,
                    pref.weight,
                    pref.created_at,
                    pref.updated_at
                ],
            )?;
            pref
        };

        Ok((updated_item, pref))
    }

    /// Updates `extracted_text` on an existing attachment row.
    pub fn set_attachment_extracted_text(
        &self,
        attachment_id: &str,
        text: Option<&str>,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE attachments SET extracted_text = ?1 WHERE id = ?2",
            params![text, attachment_id],
        )?;
        if changed == 0 {
            return Err(SecondBrainError::NotFound(format!(
                "attachment {attachment_id}"
            )));
        }
        Ok(())
    }

    /// Atomically replaces all stored chunks for `attachment_id` inside a transaction.
    pub fn replace_attachment_chunks(
        &self,
        item_id: &str,
        attachment_id: &str,
        chunks: &[String],
    ) -> Result<Vec<Chunk>> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM chunks WHERE attachment_id = ?1",
            params![attachment_id],
        )?;

        let mut inserted = Vec::with_capacity(chunks.len());
        for (idx, content) in chunks.iter().enumerate() {
            let id = Uuid::new_v4().to_string();
            let idx_i64 = i64::try_from(idx).unwrap_or(i64::MAX);
            tx.execute(
                "INSERT INTO chunks (id, item_id, attachment_id, chunk_index, content)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, item_id, attachment_id, idx_i64, content],
            )?;
            inserted.push(Chunk {
                id,
                item_id: item_id.to_string(),
                attachment_id: Some(attachment_id.to_string()),
                chunk_index: idx,
                content: content.clone(),
            });
        }

        tx.commit()?;
        Ok(inserted)
    }

    /// Lists all chunks belonging to `item_id` ordered by `attachment_id ASC, chunk_index ASC`.
    pub fn list_chunks_for_item(&self, item_id: &str) -> Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, attachment_id, chunk_index, content
             FROM chunks
             WHERE item_id = ?1
             ORDER BY attachment_id ASC, chunk_index ASC",
        )?;
        let rows = stmt.query_map(params![item_id], row_to_chunk)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Lists all chunks belonging to `attachment_id` ordered by `chunk_index ASC`.
    pub fn list_chunks_for_attachment(&self, attachment_id: &str) -> Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, attachment_id, chunk_index, content
             FROM chunks
             WHERE attachment_id = ?1
             ORDER BY chunk_index ASC",
        )?;
        let rows = stmt.query_map(params![attachment_id], row_to_chunk)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Atomically replaces all item-level chunks (`attachment_id IS NULL`) for `item_id`.
    pub fn replace_item_chunks(&self, item_id: &str, chunks: &[String]) -> Result<Vec<Chunk>> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM chunks WHERE item_id = ?1 AND attachment_id IS NULL",
            params![item_id],
        )?;

        let mut inserted = Vec::with_capacity(chunks.len());
        for (idx, content) in chunks.iter().enumerate() {
            let id = Uuid::new_v4().to_string();
            let idx_i64 = i64::try_from(idx).unwrap_or(i64::MAX);
            tx.execute(
                "INSERT INTO chunks (id, item_id, attachment_id, chunk_index, content)
                 VALUES (?1, ?2, NULL, ?3, ?4)",
                params![id, item_id, idx_i64, content],
            )?;
            inserted.push(Chunk {
                id,
                item_id: item_id.to_string(),
                attachment_id: None,
                chunk_index: idx,
                content: content.clone(),
            });
        }

        tx.commit()?;
        Ok(inserted)
    }

    /// Upserts an embedding vector for `chunk_id`, storing little-endian `f32` bytes.
    ///
    /// Rejects empty vectors (`dim == 0`).
    pub fn upsert_chunk_embedding(
        &self,
        chunk_id: &str,
        model: &str,
        vector: &[f32],
    ) -> Result<()> {
        if vector.is_empty() {
            return Err(SecondBrainError::Model(
                "embedding vector must not be empty".to_string(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let dim = i64::try_from(vector.len()).unwrap_or(i64::MAX);
        let blob = encode_f32_le(vector);
        self.conn.execute(
            "INSERT INTO embeddings (id, chunk_id, model, dim, vector)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(chunk_id) DO UPDATE SET
                 model = excluded.model,
                 dim = excluded.dim,
                 vector = excluded.vector",
            params![id, chunk_id, model, dim, blob],
        )?;
        Ok(())
    }

    /// Lists stored embeddings joined with their chunk content, optionally filtered by `model`.
    pub fn list_embeddings_with_chunks(&self, model: Option<&str>) -> Result<Vec<StoredEmbedding>> {
        let mut out = Vec::new();
        if let Some(model_name) = model {
            let mut stmt = self.conn.prepare(
                "SELECT e.chunk_id, c.item_id, e.model, e.dim, e.vector, c.content
                 FROM embeddings e
                 INNER JOIN chunks c ON c.id = e.chunk_id
                 WHERE e.model = ?1",
            )?;
            let rows = stmt.query_map(params![model_name], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Vec<u8>>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?;
            for row in rows {
                let (chunk_id, item_id, model, dim, blob, content) = row?;
                out.push(StoredEmbedding {
                    chunk_id,
                    item_id,
                    model,
                    dim: usize::try_from(dim).unwrap_or(0),
                    vector: decode_f32_le(&blob)?,
                    content,
                });
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT e.chunk_id, c.item_id, e.model, e.dim, e.vector, c.content
                 FROM embeddings e
                 INNER JOIN chunks c ON c.id = e.chunk_id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Vec<u8>>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?;
            for row in rows {
                let (chunk_id, item_id, model, dim, blob, content) = row?;
                out.push(StoredEmbedding {
                    chunk_id,
                    item_id,
                    model,
                    dim: usize::try_from(dim).unwrap_or(0),
                    vector: decode_f32_le(&blob)?,
                    content,
                });
            }
        }
        Ok(out)
    }

    /// Fetches structured booking fields for `item_id`, if present.
    pub fn get_booking_fields(&self, item_id: &str) -> Result<Option<BookingFields>> {
        self.conn
            .query_row(
                "SELECT id, item_id, kind, vendor, reference_code, origin, destination, event_date, location, amount_cents, currency, confidence, user_verified, created_at, updated_at
                 FROM booking_fields
                 WHERE item_id = ?1",
                params![item_id],
                row_to_booking_fields,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Inserts or updates booking fields for `item_id`.
    ///
    /// When `user_verified` is `false` and an existing row is already marked `user_verified == true`,
    /// the existing verified row is returned unchanged.
    pub fn upsert_booking_fields(
        &self,
        item_id: &str,
        fields: &BookingFieldsPatch,
        user_verified: bool,
    ) -> Result<BookingFields> {
        if let Some(mut existing) = self.get_booking_fields(item_id)? {
            if !user_verified && existing.user_verified {
                return Ok(existing);
            }

            if fields.booking_type.is_some() {
                existing.booking_type = fields.booking_type.clone();
            }
            if fields.vendor.is_some() {
                existing.vendor = fields.vendor.clone();
            }
            if fields.reference_code.is_some() {
                existing.reference_code = fields.reference_code.clone();
            }
            if fields.origin.is_some() {
                existing.origin = fields.origin.clone();
            }
            if fields.destination.is_some() {
                existing.destination = fields.destination.clone();
            }
            if fields.travel_date.is_some() {
                existing.travel_date = fields.travel_date.clone();
            }
            if fields.location.is_some() {
                existing.location = fields.location.clone();
            }
            if fields.amount_cents.is_some() {
                existing.amount_cents = fields.amount_cents;
            }
            if fields.currency.is_some() {
                existing.currency = fields.currency.clone();
            }
            if fields.raw_confidence.is_some() {
                existing.raw_confidence = fields.raw_confidence;
            }
            existing.user_verified = existing.user_verified || user_verified;
            existing.updated_at = now_rfc3339();

            self.conn.execute(
                "UPDATE booking_fields
                 SET kind = ?1, vendor = ?2, reference_code = ?3, origin = ?4, destination = ?5,
                     event_date = ?6, location = ?7, amount_cents = ?8, currency = ?9,
                     confidence = ?10, user_verified = ?11, updated_at = ?12
                 WHERE item_id = ?13",
                params![
                    existing.booking_type,
                    existing.vendor,
                    existing.reference_code,
                    existing.origin,
                    existing.destination,
                    existing.travel_date,
                    existing.location,
                    existing.amount_cents,
                    existing.currency,
                    existing.raw_confidence,
                    i64::from(existing.user_verified),
                    existing.updated_at,
                    item_id
                ],
            )?;
            return Ok(existing);
        }

        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let row = BookingFields {
            id,
            item_id: item_id.to_string(),
            booking_type: fields.booking_type.clone(),
            vendor: fields.vendor.clone(),
            reference_code: fields.reference_code.clone(),
            origin: fields.origin.clone(),
            destination: fields.destination.clone(),
            travel_date: fields.travel_date.clone(),
            location: fields.location.clone(),
            amount_cents: fields.amount_cents,
            currency: fields.currency.clone(),
            raw_confidence: fields.raw_confidence,
            user_verified,
            created_at: now.clone(),
            updated_at: now,
        };
        self.conn.execute(
            "INSERT INTO booking_fields (
                 id, item_id, kind, vendor, reference_code, origin, destination,
                 event_date, location, amount_cents, currency, raw_json, confidence,
                 user_verified, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, ?12, ?13, ?14, ?15)",
            params![
                row.id,
                row.item_id,
                row.booking_type,
                row.vendor,
                row.reference_code,
                row.origin,
                row.destination,
                row.travel_date,
                row.location,
                row.amount_cents,
                row.currency,
                row.raw_confidence,
                i64::from(row.user_verified),
                row.created_at,
                row.updated_at
            ],
        )?;
        Ok(row)
    }

    /// Applies a user-verified correction to an item's booking fields.
    pub fn update_booking_fields(
        &self,
        item_id: &str,
        patch: &BookingFieldsPatch,
    ) -> Result<BookingFields> {
        self.upsert_booking_fields(item_id, patch, true)
    }

    /// Lists all booking field rows ordered by `event_date ASC, item_id ASC`.
    pub fn list_all_booking_fields(&self) -> Result<Vec<BookingFields>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, kind, vendor, reference_code, origin, destination, event_date, location, amount_cents, currency, confidence, user_verified, created_at, updated_at
             FROM booking_fields
             ORDER BY event_date ASC, item_id ASC",
        )?;
        let rows = stmt.query_map([], row_to_booking_fields)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Creates a new reminder for `item_id` with a validated RFC 3339 `due_at` timestamp.
    pub fn create_reminder(&self, item_id: &str, due_at: &str) -> Result<Reminder> {
        let _item = self.get_item(item_id)?;
        let canonical_due = normalize_rfc3339_utc(due_at)?;
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO reminders (id, item_id, due_at, snoozed_until, fired_at, dismissed_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, NULL, NULL, NULL, ?4, ?5)",
            params![id, item_id, canonical_due, now, now],
        )?;
        Ok(Reminder {
            id,
            item_id: item_id.to_string(),
            due_at: canonical_due,
            snoozed_until: None,
            fired_at: None,
            dismissed_at: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Fetches a single reminder by ID, returning [`SecondBrainError::NotFound`] if missing.
    pub fn get_reminder(&self, id: &str) -> Result<Reminder> {
        self.conn
            .query_row(
                "SELECT id, item_id, due_at, snoozed_until, fired_at, dismissed_at, created_at, updated_at
                 FROM reminders WHERE id = ?1",
                params![id],
                row_to_reminder,
            )
            .optional()?
            .ok_or_else(|| SecondBrainError::NotFound(format!("reminder {id}")))
    }

    /// Lists all reminders for `item_id` ordered by effective due time ASC, `id ASC`.
    pub fn list_reminders_for_item(&self, item_id: &str) -> Result<Vec<Reminder>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, due_at, snoozed_until, fired_at, dismissed_at, created_at, updated_at
             FROM reminders WHERE item_id = ?1",
        )?;
        let rows = stmt.query_map(params![item_id], row_to_reminder)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out.sort_by(|a, b| {
            parse_utc_opt(effective_due_at(a))
                .cmp(&parse_utc_opt(effective_due_at(b)))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// Lists all non-dismissed reminders whose effective due time is `<= now + window`.
    pub fn list_due_soon(&self, now: DateTime<Utc>, window: Duration) -> Result<Vec<Reminder>> {
        let cutoff = now + window;
        let mut stmt = self.conn.prepare(
            "SELECT id, item_id, due_at, snoozed_until, fired_at, dismissed_at, created_at, updated_at
             FROM reminders WHERE dismissed_at IS NULL",
        )?;
        let rows = stmt.query_map([], row_to_reminder)?;
        let mut out = Vec::new();
        for row in rows {
            let reminder = row?;
            if let Some(due_dt) = parse_utc_opt(effective_due_at(&reminder)) {
                if due_dt <= cutoff {
                    out.push((due_dt, reminder));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
        Ok(out.into_iter().map(|(_, r)| r).collect())
    }

    /// Lists all non-dismissed, unfired reminders whose effective due time is `<= now`.
    pub fn list_due_to_fire(&self, now: DateTime<Utc>) -> Result<Vec<DueNotification>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.item_id, i.title, r.due_at, r.snoozed_until
             FROM reminders r
             INNER JOIN items i ON i.id = r.item_id
             WHERE r.dismissed_at IS NULL AND r.fired_at IS NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (reminder_id, item_id, item_title, due_at, snoozed_until) = row?;
            let effective = snoozed_until.unwrap_or(due_at);
            if let Some(due_dt) = parse_utc_opt(&effective) {
                if due_dt <= now {
                    out.push((
                        due_dt,
                        DueNotification {
                            reminder_id,
                            item_id,
                            item_title,
                            effective_due_at: effective,
                            is_overdue: due_dt < now,
                        },
                    ));
                }
            }
        }
        out.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.reminder_id.cmp(&b.1.reminder_id))
        });
        Ok(out.into_iter().map(|(_, n)| n).collect())
    }

    /// Marks a reminder as fired at `now`.
    pub fn mark_reminder_fired(&self, id: &str, now: DateTime<Utc>) -> Result<Reminder> {
        let ts = now.to_rfc3339_opts(SecondsFormat::Secs, true);
        let changed = self.conn.execute(
            "UPDATE reminders SET fired_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![ts, id],
        )?;
        if changed == 0 {
            return Err(SecondBrainError::NotFound(format!("reminder {id}")));
        }
        self.get_reminder(id)
    }

    /// Snoozes a reminder by a strictly positive `duration`, clearing `fired_at` so it re-arms.
    pub fn snooze_reminder(
        &self,
        id: &str,
        now: DateTime<Utc>,
        duration: Duration,
    ) -> Result<Reminder> {
        if duration <= Duration::zero() {
            return Err(SecondBrainError::Config(
                "snooze duration must be strictly positive".to_string(),
            ));
        }
        let snoozed_until = (now + duration).to_rfc3339_opts(SecondsFormat::Secs, true);
        let updated_at = now.to_rfc3339_opts(SecondsFormat::Secs, true);
        let changed = self.conn.execute(
            "UPDATE reminders
             SET snoozed_until = ?1, fired_at = NULL, updated_at = ?2
             WHERE id = ?3",
            params![snoozed_until, updated_at, id],
        )?;
        if changed == 0 {
            return Err(SecondBrainError::NotFound(format!("reminder {id}")));
        }
        self.get_reminder(id)
    }

    /// Dismisses a reminder permanently at `now`.
    pub fn dismiss_reminder(&self, id: &str, now: DateTime<Utc>) -> Result<Reminder> {
        let ts = now.to_rfc3339_opts(SecondsFormat::Secs, true);
        let changed = self.conn.execute(
            "UPDATE reminders SET dismissed_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![ts, id],
        )?;
        if changed == 0 {
            return Err(SecondBrainError::NotFound(format!("reminder {id}")));
        }
        self.get_reminder(id)
    }
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn derive_preference_signal(item: &Item) -> String {
    if let Some(url) = &item.source_url {
        if let Some(host) = extract_normalized_host(url) {
            return format!("domain:{host}");
        }
    }

    if let Some(token) = item
        .title
        .split(|c: char| !c.is_alphanumeric())
        .find(|t| t.len() >= 3)
    {
        return format!("title:{}", token.to_ascii_lowercase());
    }

    format!("kind:{}", item.kind.to_ascii_lowercase())
}

fn extract_normalized_host(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = without_scheme
        .split(&['/', '?', '#'][..])
        .next()?;
    let host_port = authority
        .rsplit('@')
        .next()
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    let lower = host.to_ascii_lowercase();
    let stripped = lower.strip_prefix("www.").unwrap_or(&lower);
    if stripped.is_empty() {
        None
    } else {
        Some(stripped.to_string())
    }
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

fn row_to_category(row: &rusqlite::Row<'_>) -> rusqlite::Result<Category> {
    let examples_json: String = row.get(3)?;
    let examples: Vec<String> = serde_json::from_str(&examples_json).unwrap_or_default();
    Ok(Category {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        examples,
        color: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn row_to_preference(row: &rusqlite::Row<'_>) -> rusqlite::Result<ClassificationPreference> {
    Ok(ClassificationPreference {
        id: row.get(0)?,
        signal: row.get(1)?,
        category_id: row.get(2)?,
        weight: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn row_to_chunk(row: &rusqlite::Row<'_>) -> rusqlite::Result<Chunk> {
    let chunk_index_i64: i64 = row.get(3)?;
    Ok(Chunk {
        id: row.get(0)?,
        item_id: row.get(1)?,
        attachment_id: row.get(2)?,
        chunk_index: usize::try_from(chunk_index_i64).unwrap_or(0),
        content: row.get(4)?,
    })
}

fn row_to_booking_fields(row: &rusqlite::Row<'_>) -> rusqlite::Result<BookingFields> {
    let verified_int: i64 = row.get(12)?;
    Ok(BookingFields {
        id: row.get(0)?,
        item_id: row.get(1)?,
        booking_type: row.get(2)?,
        vendor: row.get(3)?,
        reference_code: row.get(4)?,
        origin: row.get(5)?,
        destination: row.get(6)?,
        travel_date: row.get(7)?,
        location: row.get(8)?,
        amount_cents: row.get(9)?,
        currency: row.get(10)?,
        raw_confidence: row.get(11)?,
        user_verified: verified_int != 0,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn row_to_reminder(row: &rusqlite::Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder {
        id: row.get(0)?,
        item_id: row.get(1)?,
        due_at: row.get(2)?,
        snoozed_until: row.get(3)?,
        fired_at: row.get(4)?,
        dismissed_at: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn parse_utc_opt(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}
