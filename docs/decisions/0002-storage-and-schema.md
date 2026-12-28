# ADR 0002: Local Store, Schema Migrations, and Content-Addressed Attachments

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1 (`CARD-02` and downstream persistence)

## Context

SecondBrain stores all user notes, links, documents, extracted text, embeddings, booking fields, reminders, and classification preferences locally on disk with zero network requirement on the write path. The storage layer must guarantee:

1. Zero dependency on system-installed SQLite versions or missing compile-time features.
2. Safe concurrent reads with durable, crash-resilient local writes.
3. Forward-compatible schema evolution from day one.
4. Zero risk of modifying, moving, or silently destroying user-owned files on disk.

## Decision

### 1. Embedded SQLite Configuration

Use `rusqlite` with the `bundled` feature (MIT license; embeds SQLite compiled with FTS5 and foreign-key support). Every opened connection executes:

- `PRAGMA journal_mode = WAL;` — enables concurrent readers alongside a writer and better write durability/throughput.
- `PRAGMA foreign_keys = ON;` — enforces relational integrity and `ON DELETE CASCADE` rules on every connection.
- `PRAGMA busy_timeout = 5000;` — avoids spurious `SQLITE_BUSY` errors under short write contention.
- `PRAGMA synchronous = NORMAL;` — standard safe durability pairing with WAL mode.

Database file location: `AppPaths::database_path()` (`<data_dir>/secondbrain.db`).

### 2. Hand-Written Versioned Migrations

Maintain a `schema_migrations` table:

```sql
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at TEXT NOT NULL
);
```

Migrations live as an ordered static slice in `crates/secondbrain-core/src/store/migrations.rs`. When `Store::open` runs, each migration with `version` higher than the currently applied versions executes inside a SQLite transaction alongside its `INSERT INTO schema_migrations` record. Re-opening an up-to-date database is a no-op.

### 3. Schema Design Choices

- **Identifiers:** UUID v4 strings (`TEXT PRIMARY KEY`) generated via `uuid`.
- **Timestamps:** RFC 3339 UTC strings (`TEXT`) for human readability, deterministic sorting, and portable JSON export (CARD-08).
- **Separate `booking_fields` table (instead of nullable columns on `items`):** Most items are not bookings or receipts. Storing structured booking fields in a dedicated `booking_fields` table (`item_id` FK `ON DELETE CASCADE UNIQUE`) keeps `items` compact for large scans (CARD-09) and allows CARD-06 to evolve structured extraction without altering `items`.
- **Defer `items_fts` virtual table to CARD-05 (migration 0002):** Migration 0001 creates all core relational tables (`categories`, `items`, `booking_fields`, `attachments`, `reminders`, `chunks`, `embeddings`, `classification_preferences`) and foreign-key indexes. Adding the FTS5 virtual table and sync triggers in CARD-05 avoids shipping untested triggers in CARD-02 and exercises versioned migration upgrades in practice.
- **Embeddings storage:** Stored as raw little-endian `f32` bytes in `embeddings.vector` (`BLOB`) alongside `model` and `dim` (`INTEGER`), unique per `chunk_id`.

### 4. Content-Addressed Attachment Store

- **Layout:** `<attachments_dir>/<sha256[0..2]>/<sha256>` (two-hex-character shard prefix keeps directory sizes manageable).
- **Copy-not-move:** Ingesting a file streams and hashes a copy into a temporary file, then persists it to the target blob path (only if absent). The source file on disk is never moved, renamed, or modified.
- **Deduplication:** Identical content hashes to the same `sha256` and shares a single blob file on disk; each attachment record still has its own row with its `original_name`, `mime_type`, and `item_id`.
- **Path-traversal safety:** `get_blob_path(sha256)` strictly requires exactly 64 lowercase ASCII hex characters (`[0-9a-f]{64}`), rejecting separators, `..`, uppercase, or wrong length.
- **Explicit delete guard:** Deleting an `attachments` row (or cascading from deleting an `items` row) never removes the underlying blob file. Blob removal requires an explicit call with `confirm = true` and zero remaining references in `attachments`.

### 5. Permissive Crates Added for CARD-02

- `rusqlite` (with `bundled` feature) — MIT
- `sha2` — MIT OR Apache-2.0
- `uuid` (with `v4` feature) — MIT OR Apache-2.0
- `chrono` (with `clock` and `std` features) — MIT OR Apache-2.0

Exact resolved versions from `Cargo.lock` must be recorded in `DEPENDENCIES.md`.

## Consequences

### Positive

- Self-contained builds with no system SQLite version drift.
- Strong data-safety guarantees: original files untouched, copy-only ingestion, WAL durability, foreign keys enforced, no silent blob deletion.
- Clean foundation ready for CARD-03 through CARD-09 with zero schema churn on `items`.

### Trade-offs

- Bundled SQLite adds a small one-time compile cost (cached by Cargo thereafter).
- Orphaned blobs remain on disk until explicit cleanup is invoked with confirmation.
