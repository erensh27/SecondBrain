//! Hand-written, versioned SQLite schema migrations.

use std::collections::BTreeSet;

use chrono::{SecondsFormat, Utc};
use rusqlite::Connection;

use crate::error::{Result, SecondBrainError};

/// A single versioned schema migration.
pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Ordered list of all schema migrations for `secondbrain-core`.
pub const SCHEMA_MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "0001_initial_schema",
    sql: r#"
CREATE TABLE categories (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    description TEXT NOT NULL DEFAULT '',
    examples_json TEXT NOT NULL DEFAULT '[]',
    color TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE items (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    source_url TEXT,
    kind TEXT NOT NULL,
    category_id TEXT REFERENCES categories(id) ON DELETE SET NULL,
    category_confidence REAL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE booking_fields (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL UNIQUE REFERENCES items(id) ON DELETE CASCADE,
    kind TEXT,
    vendor TEXT,
    reference_code TEXT,
    event_date TEXT,
    location TEXT,
    amount_cents INTEGER,
    currency TEXT,
    raw_json TEXT,
    confidence REAL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE attachments (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    original_name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    extracted_text TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE reminders (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    due_at TEXT NOT NULL,
    snoozed_until TEXT,
    fired_at TEXT,
    dismissed_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE chunks (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    attachment_id TEXT REFERENCES attachments(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,
    content TEXT NOT NULL
);

CREATE TABLE embeddings (
    id TEXT PRIMARY KEY,
    chunk_id TEXT NOT NULL UNIQUE REFERENCES chunks(id) ON DELETE CASCADE,
    model TEXT NOT NULL,
    dim INTEGER NOT NULL,
    vector BLOB NOT NULL
);

CREATE TABLE classification_preferences (
    id TEXT PRIMARY KEY,
    signal TEXT NOT NULL,
    category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    weight REAL NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_items_category_id ON items(category_id);
CREATE INDEX idx_items_created_at ON items(created_at);
CREATE INDEX idx_attachments_item_id ON attachments(item_id);
CREATE INDEX idx_attachments_sha256 ON attachments(sha256);
CREATE INDEX idx_reminders_item_id ON reminders(item_id);
CREATE INDEX idx_reminders_due_at ON reminders(due_at);
CREATE INDEX idx_chunks_item_id ON chunks(item_id);
CREATE INDEX idx_classification_preferences_category_id ON classification_preferences(category_id);
"#,
    },
    Migration {
        version: 2,
        name: "0002_fts_search",
        sql: r#"
CREATE VIRTUAL TABLE items_fts USING fts5(
    item_id UNINDEXED,
    title,
    body,
    source_url
);

CREATE VIRTUAL TABLE chunks_fts USING fts5(
    chunk_id UNINDEXED,
    item_id UNINDEXED,
    content
);

INSERT INTO items_fts (item_id, title, body, source_url)
SELECT id, title, body, COALESCE(source_url, '') FROM items;

INSERT INTO chunks_fts (chunk_id, item_id, content)
SELECT id, item_id, content FROM chunks;

CREATE TRIGGER items_fts_ai AFTER INSERT ON items BEGIN
    INSERT INTO items_fts (item_id, title, body, source_url)
    VALUES (new.id, new.title, new.body, COALESCE(new.source_url, ''));
END;

CREATE TRIGGER items_fts_ad AFTER DELETE ON items BEGIN
    DELETE FROM items_fts WHERE item_id = old.id;
END;

CREATE TRIGGER items_fts_au AFTER UPDATE ON items BEGIN
    DELETE FROM items_fts WHERE item_id = old.id;
    INSERT INTO items_fts (item_id, title, body, source_url)
    VALUES (new.id, new.title, new.body, COALESCE(new.source_url, ''));
END;

CREATE TRIGGER chunks_fts_ai AFTER INSERT ON chunks BEGIN
    INSERT INTO chunks_fts (chunk_id, item_id, content)
    VALUES (new.id, new.item_id, new.content);
END;

CREATE TRIGGER chunks_fts_ad AFTER DELETE ON chunks BEGIN
    DELETE FROM chunks_fts WHERE chunk_id = old.id;
END;

CREATE TRIGGER chunks_fts_au AFTER UPDATE ON chunks BEGIN
    DELETE FROM chunks_fts WHERE chunk_id = old.id;
    INSERT INTO chunks_fts (chunk_id, item_id, content)
    VALUES (new.id, new.item_id, new.content);
END;
"#,
    },
    Migration {
        version: 3,
        name: "0003_booking_fields_ext",
        sql: r#"
ALTER TABLE booking_fields ADD COLUMN origin TEXT;
ALTER TABLE booking_fields ADD COLUMN destination TEXT;
ALTER TABLE booking_fields ADD COLUMN user_verified INTEGER NOT NULL DEFAULT 0;
CREATE INDEX idx_booking_fields_event_date ON booking_fields(event_date);
CREATE INDEX idx_booking_fields_destination ON booking_fields(destination);
"#,
    },
];

const CREATE_SCHEMA_MIGRATIONS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at TEXT NOT NULL
);
"#;

/// Returns all applied migration versions sorted in ascending order.
pub fn applied_versions(conn: &Connection) -> Result<Vec<i64>> {
    conn.execute_batch(CREATE_SCHEMA_MIGRATIONS_SQL)?;
    let mut stmt = conn.prepare("SELECT version FROM schema_migrations ORDER BY version ASC")?;
    let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
    let mut versions = Vec::new();
    for version in rows {
        versions.push(version?);
    }
    Ok(versions)
}

/// Applies all pending migrations from [`SCHEMA_MIGRATIONS`] atomically.
pub fn apply_migrations(conn: &mut Connection) -> Result<()> {
    conn.execute_batch(CREATE_SCHEMA_MIGRATIONS_SQL)?;
    let applied: BTreeSet<i64> = applied_versions(conn)?.into_iter().collect();

    for migration in SCHEMA_MIGRATIONS {
        if applied.contains(&migration.version) {
            continue;
        }

        let tx = conn.transaction()?;
        if let Err(err) = tx.execute_batch(migration.sql) {
            return Err(SecondBrainError::Migration {
                version: migration.version,
                message: err.to_string(),
            });
        }

        let applied_at = Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true);
        if let Err(err) = tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![migration.version, migration.name, applied_at],
        ) {
            return Err(SecondBrainError::Migration {
                version: migration.version,
                message: err.to_string(),
            });
        }

        if let Err(err) = tx.commit() {
            return Err(SecondBrainError::Migration {
                version: migration.version,
                message: err.to_string(),
            });
        }
    }

    Ok(())
}
