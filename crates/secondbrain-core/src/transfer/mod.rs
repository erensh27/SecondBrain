//! Portable backup export and SHA-256-verified transactional import.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use chrono::{SecondsFormat, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{Result, SecondBrainError};
use crate::store::attachments::{blob_path_for, validate_sha256};
use crate::store::{decode_f32_le, encode_f32_le, Store};
use crate::CRATE_VERSION;

/// Current backup manifest format version.
pub const EXPORT_FORMAT_VERSION: u32 = 1;

/// Filename of the JSON manifest inside a backup directory.
pub const EXPORT_MANIFEST_FILENAME: &str = "export.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportCategory {
    pub id: String,
    pub name: String,
    pub description: String,
    pub examples_json: String,
    pub color: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportItem {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportBookingFields {
    pub id: String,
    pub item_id: String,
    pub kind: Option<String>,
    pub vendor: Option<String>,
    pub reference_code: Option<String>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub event_date: Option<String>,
    pub location: Option<String>,
    pub amount_cents: Option<i64>,
    pub currency: Option<String>,
    pub raw_json: Option<String>,
    pub confidence: Option<f64>,
    pub user_verified: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportAttachment {
    pub id: String,
    pub item_id: String,
    pub original_name: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub extracted_text: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportReminder {
    pub id: String,
    pub item_id: String,
    pub due_at: String,
    pub snoozed_until: Option<String>,
    pub fired_at: Option<String>,
    pub dismissed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportChunk {
    pub id: String,
    pub item_id: String,
    pub attachment_id: Option<String>,
    pub chunk_index: i64,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportEmbedding {
    pub id: String,
    pub chunk_id: String,
    pub model: String,
    pub dim: i64,
    pub vector: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPreference {
    pub id: String,
    pub signal: String,
    pub category_id: String,
    pub weight: f64,
    pub created_at: String,
    pub updated_at: String,
}

/// Complete portable backup manifest stored in `export.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportManifest {
    pub format_version: u32,
    pub app_version: String,
    pub schema_version: i64,
    pub exported_at: String,
    pub categories: Vec<ExportCategory>,
    pub items: Vec<ExportItem>,
    pub booking_fields: Vec<ExportBookingFields>,
    pub attachments: Vec<ExportAttachment>,
    pub reminders: Vec<ExportReminder>,
    pub chunks: Vec<ExportChunk>,
    pub embeddings: Vec<ExportEmbedding>,
    pub classification_preferences: Vec<ExportPreference>,
}

/// Counts of records and blobs written by [`export_backup`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportSummary {
    pub categories: usize,
    pub items: usize,
    pub booking_fields: usize,
    pub attachments: usize,
    pub blobs_copied: usize,
    pub reminders: usize,
    pub chunks: usize,
    pub embeddings: usize,
    pub classification_preferences: usize,
}

/// Counts of records and blobs restored by [`import_backup`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub categories: usize,
    pub items: usize,
    pub booking_fields: usize,
    pub attachments: usize,
    pub blobs_copied: usize,
    pub reminders: usize,
    pub chunks: usize,
    pub embeddings: usize,
    pub classification_preferences: usize,
}

/// Exports all database tables and referenced attachment blobs into `target_dir`.
pub fn export_backup(store: &Store, target_dir: &Path) -> Result<ExportSummary> {
    let target_attachments = target_dir.join("attachments");
    fs::create_dir_all(&target_attachments)?;

    let conn = store.conn();

    let categories = query_categories(conn)?;
    let items = query_items(conn)?;
    let booking_fields = query_booking_fields(conn)?;
    let attachments = query_attachments(conn)?;
    let reminders = query_reminders(conn)?;
    let chunks = query_chunks(conn)?;
    let embeddings = query_embeddings(conn)?;
    let classification_preferences = query_preferences(conn)?;

    let mut unique_hashes = BTreeSet::new();
    for att in &attachments {
        validate_sha256(&att.sha256)?;
        unique_hashes.insert(att.sha256.clone());
    }

    let mut blobs_copied = 0usize;
    for sha256 in &unique_hashes {
        let src = store.get_blob_path(sha256)?;
        let dst = blob_path_for(&target_attachments, sha256)?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        if !src.exists() {
            return Err(SecondBrainError::NotFound(format!(
                "missing attachment blob {sha256}"
            )));
        }
        fs::copy(&src, &dst)?;
        blobs_copied += 1;
    }

    let manifest = ExportManifest {
        format_version: EXPORT_FORMAT_VERSION,
        app_version: CRATE_VERSION.to_string(),
        schema_version: store.schema_version()?,
        exported_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        categories,
        items,
        booking_fields,
        attachments,
        reminders,
        chunks,
        embeddings,
        classification_preferences,
    };

    let manifest_path = target_dir.join(EXPORT_MANIFEST_FILENAME);
    let tmp_path = target_dir.join(format!(".export.tmp-{}", Uuid::new_v4()));
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|err| SecondBrainError::Config(format!("failed to serialize export manifest: {err}")))?;
    if let Err(err) = fs::write(&tmp_path, json) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    if let Err(err) = fs::rename(&tmp_path, &manifest_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }

    Ok(ExportSummary {
        categories: manifest.categories.len(),
        items: manifest.items.len(),
        booking_fields: manifest.booking_fields.len(),
        attachments: manifest.attachments.len(),
        blobs_copied,
        reminders: manifest.reminders.len(),
        chunks: manifest.chunks.len(),
        embeddings: manifest.embeddings.len(),
        classification_preferences: manifest.classification_preferences.len(),
    })
}

/// Verifies and imports a backup directory created by [`export_backup`] into `store`.
///
/// All referenced attachment blobs are SHA-256 verified **before** mutating the database.
/// Database writes execute inside a single transaction using `INSERT OR REPLACE` so
/// re-importing the same backup is idempotent.
pub fn import_backup(store: &mut Store, source_dir: &Path) -> Result<ImportSummary> {
    let manifest_path = source_dir.join(EXPORT_MANIFEST_FILENAME);
    if !manifest_path.exists() {
        return Err(SecondBrainError::NotFound(format!(
            "missing backup manifest: {}",
            manifest_path.display()
        )));
    }

    let raw = fs::read_to_string(&manifest_path)?;
    let manifest: ExportManifest = serde_json::from_str(&raw)
        .map_err(|err| SecondBrainError::Config(format!("invalid backup manifest JSON: {err}")))?;

    if manifest.format_version != EXPORT_FORMAT_VERSION {
        return Err(SecondBrainError::Config(format!(
            "unsupported backup format_version {}",
            manifest.format_version
        )));
    }

    let source_attachments = source_dir.join("attachments");
    let mut unique_hashes = BTreeSet::new();
    for att in &manifest.attachments {
        validate_sha256(&att.sha256)?;
        unique_hashes.insert(att.sha256.clone());
    }

    // Verify all referenced blobs before mutating the database.
    for sha256 in &unique_hashes {
        let blob_path = blob_path_for(&source_attachments, sha256)?;
        if !blob_path.exists() {
            return Err(SecondBrainError::Config(format!(
                "backup is missing attachment blob {sha256}"
            )));
        }
        let actual = compute_file_sha256(&blob_path)?;
        if actual != *sha256 {
            return Err(SecondBrainError::Config(format!(
                "SHA-256 mismatch for blob {sha256}: found {actual}"
            )));
        }
    }

    let tx = store.conn_mut().transaction()?;

    for c in &manifest.categories {
        tx.execute(
            "INSERT OR REPLACE INTO categories (id, name, description, examples_json, color, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![c.id, c.name, c.description, c.examples_json, c.color, c.created_at, c.updated_at],
        )?;
    }

    for i in &manifest.items {
        tx.execute(
            "INSERT OR REPLACE INTO items (id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![i.id, i.title, i.body, i.source_url, i.kind, i.category_id, i.category_confidence, i.created_at, i.updated_at],
        )?;
    }

    for b in &manifest.booking_fields {
        tx.execute(
            "INSERT OR REPLACE INTO booking_fields (
                 id, item_id, kind, vendor, reference_code, origin, destination,
                 event_date, location, amount_cents, currency, raw_json, confidence,
                 user_verified, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                b.id,
                b.item_id,
                b.kind,
                b.vendor,
                b.reference_code,
                b.origin,
                b.destination,
                b.event_date,
                b.location,
                b.amount_cents,
                b.currency,
                b.raw_json,
                b.confidence,
                i64::from(b.user_verified),
                b.created_at,
                b.updated_at
            ],
        )?;
    }

    for a in &manifest.attachments {
        tx.execute(
            "INSERT OR REPLACE INTO attachments (id, item_id, original_name, mime_type, size_bytes, sha256, extracted_text, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![a.id, a.item_id, a.original_name, a.mime_type, a.size_bytes, a.sha256, a.extracted_text, a.created_at],
        )?;
    }

    for r in &manifest.reminders {
        tx.execute(
            "INSERT OR REPLACE INTO reminders (id, item_id, due_at, snoozed_until, fired_at, dismissed_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![r.id, r.item_id, r.due_at, r.snoozed_until, r.fired_at, r.dismissed_at, r.created_at, r.updated_at],
        )?;
    }

    for ch in &manifest.chunks {
        tx.execute(
            "INSERT OR REPLACE INTO chunks (id, item_id, attachment_id, chunk_index, content)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![ch.id, ch.item_id, ch.attachment_id, ch.chunk_index, ch.content],
        )?;
    }

    for e in &manifest.embeddings {
        let blob = encode_f32_le(&e.vector);
        tx.execute(
            "INSERT OR REPLACE INTO embeddings (id, chunk_id, model, dim, vector)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![e.id, e.chunk_id, e.model, e.dim, blob],
        )?;
    }

    for p in &manifest.classification_preferences {
        tx.execute(
            "INSERT OR REPLACE INTO classification_preferences (id, signal, category_id, weight, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![p.id, p.signal, p.category_id, p.weight, p.created_at, p.updated_at],
        )?;
    }

    tx.commit()?;

    // Copy verified blobs into the target store (dedup, never overwrite).
    let target_attachments = store.paths().attachments_dir();
    let mut blobs_copied = 0usize;
    for sha256 in &unique_hashes {
        let src = blob_path_for(&source_attachments, sha256)?;
        let dst = blob_path_for(&target_attachments, sha256)?;
        if dst.exists() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&src, &dst)?;
        blobs_copied += 1;
    }

    Ok(ImportSummary {
        categories: manifest.categories.len(),
        items: manifest.items.len(),
        booking_fields: manifest.booking_fields.len(),
        attachments: manifest.attachments.len(),
        blobs_copied,
        reminders: manifest.reminders.len(),
        chunks: manifest.chunks.len(),
        embeddings: manifest.embeddings.len(),
        classification_preferences: manifest.classification_preferences.len(),
    })
}

fn compute_file_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(digest.len() * 2);
    for &b in digest.as_slice() {
        out.push(HEX_DIGITS[(b >> 4) as usize] as char);
        out.push(HEX_DIGITS[(b & 0x0f) as usize] as char);
    }
    Ok(out)
}

fn query_categories(conn: &rusqlite::Connection) -> Result<Vec<ExportCategory>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, description, examples_json, color, created_at, updated_at FROM categories ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ExportCategory {
            id: row.get(0)?,
            name: row.get(1)?,
            description: row.get(2)?,
            examples_json: row.get(3)?,
            color: row.get(4)?,
            created_at: row.get(5)?,
            updated_at: row.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn query_items(conn: &rusqlite::Connection) -> Result<Vec<ExportItem>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at FROM items ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ExportItem {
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
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn query_booking_fields(conn: &rusqlite::Connection) -> Result<Vec<ExportBookingFields>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_id, kind, vendor, reference_code, origin, destination, event_date, location, amount_cents, currency, raw_json, confidence, user_verified, created_at, updated_at
         FROM booking_fields ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let verified: i64 = row.get(13)?;
        Ok(ExportBookingFields {
            id: row.get(0)?,
            item_id: row.get(1)?,
            kind: row.get(2)?,
            vendor: row.get(3)?,
            reference_code: row.get(4)?,
            origin: row.get(5)?,
            destination: row.get(6)?,
            event_date: row.get(7)?,
            location: row.get(8)?,
            amount_cents: row.get(9)?,
            currency: row.get(10)?,
            raw_json: row.get(11)?,
            confidence: row.get(12)?,
            user_verified: verified != 0,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn query_attachments(conn: &rusqlite::Connection) -> Result<Vec<ExportAttachment>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_id, original_name, mime_type, size_bytes, sha256, extracted_text, created_at FROM attachments ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ExportAttachment {
            id: row.get(0)?,
            item_id: row.get(1)?,
            original_name: row.get(2)?,
            mime_type: row.get(3)?,
            size_bytes: row.get(4)?,
            sha256: row.get(5)?,
            extracted_text: row.get(6)?,
            created_at: row.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn query_reminders(conn: &rusqlite::Connection) -> Result<Vec<ExportReminder>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_id, due_at, snoozed_until, fired_at, dismissed_at, created_at, updated_at FROM reminders ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ExportReminder {
            id: row.get(0)?,
            item_id: row.get(1)?,
            due_at: row.get(2)?,
            snoozed_until: row.get(3)?,
            fired_at: row.get(4)?,
            dismissed_at: row.get(5)?,
            created_at: row.get(6)?,
            updated_at: row.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn query_chunks(conn: &rusqlite::Connection) -> Result<Vec<ExportChunk>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_id, attachment_id, chunk_index, content FROM chunks ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ExportChunk {
            id: row.get(0)?,
            item_id: row.get(1)?,
            attachment_id: row.get(2)?,
            chunk_index: row.get(3)?,
            content: row.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn query_embeddings(conn: &rusqlite::Connection) -> Result<Vec<ExportEmbedding>> {
    let mut stmt =
        conn.prepare("SELECT id, chunk_id, model, dim, vector FROM embeddings ORDER BY id ASC")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, Vec<u8>>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for r in rows {
        let (id, chunk_id, model, dim, blob) = r?;
        out.push(ExportEmbedding {
            id,
            chunk_id,
            model,
            dim,
            vector: decode_f32_le(&blob)?,
        });
    }
    Ok(out)
}

fn query_preferences(conn: &rusqlite::Connection) -> Result<Vec<ExportPreference>> {
    let mut stmt = conn.prepare(
        "SELECT id, signal, category_id, weight, created_at, updated_at FROM classification_preferences ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ExportPreference {
            id: row.get(0)?,
            signal: row.get(1)?,
            category_id: row.get(2)?,
            weight: row.get(3)?,
            created_at: row.get(4)?,
            updated_at: row.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}
