# CARD-02: Local Store & Schema Migrations

## Goal

Implement the local SQLite persistence layer (`store` module) with bundled SQLite in WAL mode, foreign keys enabled, atomic hand-written versioned schema migrations, content-addressed copy-only attachment storage, and local-only CRUD APIs for items and attachments.

## Checklist Mapping

- `ROADMAP.md` row **2**: Local store & schema migrations (`CARD-02`).

## Concrete Behavior & API/Schema Contract

### 1. Dependencies (update `crates/secondbrain-core/Cargo.toml` and `DEPENDENCIES.md`)

- `rusqlite` with `features = ["bundled"]` (MIT)
- `sha2` (MIT OR Apache-2.0)
- `uuid` with `features = ["v4"]` (MIT OR Apache-2.0)
- `chrono` with `default-features = false, features = ["clock", "std"]` (MIT OR Apache-2.0)

Record the exact resolved version from `Cargo.lock`, SPDX license, and purpose for every new crate in `DEPENDENCIES.md`.

### 2. Error Variants (`crates/secondbrain-core/src/error.rs`)

Add only the minimal variants needed by `store`:

- `Database(#[from] rusqlite::Error)` — `#[error("Database error: {0}")]`
- `NotFound(String)` — `#[error("Not found: {0}")]`
- `Migration { version: i64, message: String }` — `#[error("Migration {version} failed: {message}")]`

### 3. Module Layout (`crates/secondbrain-core/src/store/`)

Export `pub mod store;` from `crates/secondbrain-core/src/lib.rs`, with:

- `store/mod.rs` — `Store`, `Item`, `NewItem`, `UpdateItem`, `Attachment`, `BlobRef`, `Store::open`, CRUD methods, attachment methods.
- `store/migrations.rs` — `SCHEMA_MIGRATIONS` static slice, `apply_migrations(&mut Connection) -> Result<()>`, `applied_versions(&Connection) -> Result<Vec<i64>>`.
- `store/attachments.rs` — content-addressed copy/dedup/hash/validation helpers.

### 4. SQLite Connection Configuration (`Store::open(paths: &AppPaths) -> Result<Self>`)

1. Call `paths.ensure_dirs()?`.
2. Open `rusqlite::Connection::open(paths.database_path())?`.
3. Configure connection PRAGMAs:
   - `PRAGMA journal_mode = WAL;`
   - `PRAGMA foreign_keys = ON;`
   - `PRAGMA busy_timeout = 5000;`
   - `PRAGMA synchronous = NORMAL;`
4. Run `apply_migrations(&mut conn)?`.
5. Zero network calls anywhere on open, read, or write paths.

Also provide `Store::in_memory() -> Result<Self>` only if helpful for tests — not required; prefer real temp `AppPaths` in integration tests so WAL and file copying are genuinely exercised.

### 5. Migration `0001_initial_schema`

`schema_migrations` tracking table:

```sql
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    applied_at TEXT NOT NULL
);
```

Tables created in migration `0001`:

- `categories`:
  - `id TEXT PRIMARY KEY`
  - `name TEXT NOT NULL UNIQUE`
  - `description TEXT NOT NULL DEFAULT ''`
  - `examples_json TEXT NOT NULL DEFAULT '[]'`
  - `color TEXT`
  - `created_at TEXT NOT NULL`
  - `updated_at TEXT NOT NULL`
- `items`:
  - `id TEXT PRIMARY KEY`
  - `title TEXT NOT NULL`
  - `body TEXT NOT NULL DEFAULT ''`
  - `source_url TEXT`
  - `kind TEXT NOT NULL`
  - `category_id TEXT REFERENCES categories(id) ON DELETE SET NULL`
  - `category_confidence REAL`
  - `created_at TEXT NOT NULL`
  - `updated_at TEXT NOT NULL`
- `booking_fields`:
  - `id TEXT PRIMARY KEY`
  - `item_id TEXT NOT NULL UNIQUE REFERENCES items(id) ON DELETE CASCADE`
  - `kind TEXT`
  - `vendor TEXT`
  - `reference_code TEXT`
  - `event_date TEXT`
  - `location TEXT`
  - `amount_cents INTEGER`
  - `currency TEXT`
  - `raw_json TEXT`
  - `confidence REAL`
  - `created_at TEXT NOT NULL`
  - `updated_at TEXT NOT NULL`
- `attachments`:
  - `id TEXT PRIMARY KEY`
  - `item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE`
  - `original_name TEXT NOT NULL`
  - `mime_type TEXT NOT NULL`
  - `size_bytes INTEGER NOT NULL`
  - `sha256 TEXT NOT NULL`
  - `extracted_text TEXT`
  - `created_at TEXT NOT NULL`
- `reminders`:
  - `id TEXT PRIMARY KEY`
  - `item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE`
  - `due_at TEXT NOT NULL`
  - `snoozed_until TEXT`
  - `fired_at TEXT`
  - `dismissed_at TEXT`
  - `created_at TEXT NOT NULL`
  - `updated_at TEXT NOT NULL`
- `chunks`:
  - `id TEXT PRIMARY KEY`
  - `item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE`
  - `attachment_id TEXT REFERENCES attachments(id) ON DELETE CASCADE`
  - `chunk_index INTEGER NOT NULL`
  - `content TEXT NOT NULL`
- `embeddings`:
  - `id TEXT PRIMARY KEY`
  - `chunk_id TEXT NOT NULL UNIQUE REFERENCES chunks(id) ON DELETE CASCADE`
  - `model TEXT NOT NULL`
  - `dim INTEGER NOT NULL`
  - `vector BLOB NOT NULL`
- `classification_preferences`:
  - `id TEXT PRIMARY KEY`
  - `signal TEXT NOT NULL`
  - `category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE`
  - `weight REAL NOT NULL`
  - `created_at TEXT NOT NULL`
  - `updated_at TEXT NOT NULL`

Indexes:
- `idx_items_category_id ON items(category_id)`
- `idx_items_created_at ON items(created_at)`
- `idx_attachments_item_id ON attachments(item_id)`
- `idx_attachments_sha256 ON attachments(sha256)`
- `idx_reminders_item_id ON reminders(item_id)`
- `idx_reminders_due_at ON reminders(due_at)`
- `idx_chunks_item_id ON chunks(item_id)`
- `idx_classification_preferences_category_id ON classification_preferences(category_id)`

FTS5 virtual table `items_fts` and sync triggers are intentionally deferred to CARD-05 (migration 0002), per ADR 0002.

### 6. Content-Addressed Attachment Store

- Blob path format: `<attachments_dir>/<sha256[0..2]>/<sha256>`.
- Validation helper `validate_sha256(sha256: &str) -> Result<()>`:
  - Must be exactly 64 bytes and every byte must be lowercase ASCII hex (`'0'..='9' | 'a'..='f'`).
  - Any other input (empty, wrong length, uppercase, `/`, `\`, `..`) returns `Err(SecondBrainError::InvalidPath(_))`.
- `get_blob_path(&self, sha256: &str) -> Result<PathBuf>`:
  - Calls `validate_sha256(sha256)?`.
  - Returns `self.paths.attachments_dir().join(&sha256[0..2]).join(sha256)`.
- `attach_file_copy(&self, item_id: &str, source_path: &Path, mime_type: &str) -> Result<Attachment>`:
  - Verifies `item_id` exists (otherwise `Err(SecondBrainError::NotFound(_))` or FK error).
  - Opens `source_path` for reading (never moves, renames, or truncates `source_path`).
  - Streams content to compute SHA-256 and `size_bytes`, writing bytes to a temporary file inside the target shard directory (or skipping copy write if blob already exists after verifying/computing hash).
  - If the final blob path does not exist, atomically renames the temp file into place; if it already exists, removes the temp file so existing blob is preserved (dedup).
  - Inserts a new `attachments` row with generated UUID v4, `original_name` taken from `source_path.file_name()`, `mime_type`, `size_bytes`, lowercase hex `sha256`, `extracted_text: None`, and UTC RFC 3339 `created_at`.
  - Returns the created `Attachment`.
- `list_attachments_for_item(&self, item_id: &str) -> Result<Vec<Attachment>>` ordered by `created_at ASC, id ASC`.
- `delete_attachment_record(&self, attachment_id: &str) -> Result<Attachment>`:
  - Deletes only the DB row and returns the deleted record (or `Err(SecondBrainError::NotFound(_))`).
  - **NEVER** deletes the blob file on disk.
- `remove_unreferenced_blob(&self, sha256: &str, confirm: bool) -> Result<bool>`:
  - Calls `validate_sha256(sha256)?`.
  - If `!confirm`, returns `Ok(false)` without touching disk.
  - Checks `SELECT COUNT(*) FROM attachments WHERE sha256 = ?1`. If count > 0, returns `Ok(false)` without touching disk.
  - If blob exists and count == 0, removes the file and returns `Ok(true)`; if already absent, returns `Ok(false)`.

### 7. Item CRUD API on `Store`

- Structs (`#[derive(Debug, Clone, PartialEq)]`):
  - `Item`: `id`, `title`, `body`, `source_url: Option<String>`, `kind`, `category_id: Option<String>`, `category_confidence: Option<f64>`, `created_at`, `updated_at`.
  - `NewItem`: `title`, `body`, `source_url: Option<String>`, `kind`, `category_id: Option<String>`, `category_confidence: Option<f64>`.
  - `UpdateItem`: `title: Option<String>`, `body: Option<String>`, `source_url: Option<Option<String>>`, `kind: Option<String>`, `category_id: Option<Option<String>>`, `category_confidence: Option<Option<f64>>`.
  - `Attachment`: `id`, `item_id`, `original_name`, `mime_type`, `size_bytes: u64`, `sha256`, `extracted_text: Option<String>`, `created_at`.
- Methods:
  - `create_item(&self, new: NewItem) -> Result<Item>`
  - `get_item(&self, id: &str) -> Result<Item>` (returns `Err(SecondBrainError::NotFound(_))` if missing)
  - `list_items(&self, limit: usize, offset: usize) -> Result<Vec<Item>>` (ordered by `created_at DESC, id ASC`)
  - `update_item(&self, id: &str, patch: UpdateItem) -> Result<Item>` (updates `updated_at`; returns `NotFound` if missing)
  - `delete_item(&self, id: &str) -> Result<()>` (returns `NotFound` if missing; cascades DB rows in `attachments`, `booking_fields`, `reminders`, `chunks`, `embeddings`; never deletes blobs on disk)
  - `schema_version(&self) -> Result<i64>` (returns latest applied migration version, or `0` if none)
  - `journal_mode(&self) -> Result<String>` (returns active SQLite `journal_mode` pragma value, lowercased)
  - `foreign_keys_enabled(&self) -> Result<bool>` (returns active SQLite `foreign_keys` pragma value)

## Edge Cases

1. Re-opening an already-migrated database must not re-run migration `0001` or fail.
2. Foreign key violation (e.g., inserting an `item` with a non-existent `category_id` or attaching to a non-existent `item_id`) must fail rather than silently succeeding.
3. Deleting an `item` cascades deletion of its `attachments` DB rows, while leaving the content-addressed blob files intact on disk.
4. Attaching the same file content twice (same or different filenames, same or different items) must produce two `attachments` rows sharing the exact same `sha256` and a single blob file on disk.
5. Source file passed to `attach_file_copy` must still exist at its original path with identical bytes after attachment.
6. `get_blob_path` and `remove_unreferenced_blob` must reject traversal attempts (`../...`, `/etc/passwd`, uppercase hex, short/long strings) with `Err(SecondBrainError::InvalidPath(_))`.
7. `remove_unreferenced_blob` with `confirm = false` or while still referenced by an `attachments` row must leave the blob intact and return `Ok(false)`.
8. Attaching a non-existent source file must return an error without leaving an orphan `attachments` row or partial blob file.

## Non-Goals

- No FTS5 virtual table or vector similarity search (CARD-05).
- No `categories.yaml` loader or local model HTTP client (CARD-03).
- No PDF extraction, OCR, chunking, or thumbnail generation (CARD-04).
- No booking field parser/queries (CARD-06).
- No reminder scheduling logic (CARD-07).
- No JSON export/import (CARD-08).
- No network I/O anywhere in `store`.

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/store_integration.rs` (using a unique temp dir per test and real files on disk, cleaned up on drop/end):

1. `store_opens_with_wal_and_foreign_keys` — verifies `journal_mode() == "wal"`, `foreign_keys_enabled() == true`, `schema_version() == 1`, and expected tables exist in `sqlite_master`.
2. `store_migrations_are_idempotent` — closes and re-opens the same DB path; asserts `schema_version() == 1` and `schema_migrations` has exactly 1 row.
3. `store_item_crud_round_trip` — creates an item, gets it back, lists it with pagination, updates title/body/source_url, verifies `updated_at` changes or is valid RFC 3339, deletes it, verifies `get_item` returns `NotFound`.
4. `store_foreign_keys_enforced` — attempts to create an item with a missing `category_id` and expects an error; attaches to a missing `item_id` and expects an error.
5. `store_attach_file_copy_leaves_original_and_deduplicates` — creates a real temp source file, attaches it to item A, asserts original file still exists with identical bytes, asserts blob exists at `<attachments_dir>/<sha256[0..2]>/<sha256>` with identical bytes, copies the exact content to a second filename, attaches to item B, asserts both attachment rows share the same `sha256` and there is only one blob file in that shard directory.
6. `store_delete_item_cascades_db_rows_but_keeps_blob` — attaches a file, deletes the owning item, asserts `list_attachments_for_item` is empty, asserts the blob file STILL exists on disk.
7. `store_blob_path_rejects_traversal_and_invalid_hashes` — tests `../`, `/`, `\`, uppercase hex, short hex, empty string; all return `Err(SecondBrainError::InvalidPath(_))`.
8. `store_remove_unreferenced_blob_respects_confirm_and_refs` — verifies `confirm = false` keeps blob (`Ok(false)`), `confirm = true` while referenced keeps blob (`Ok(false)`), and `confirm = true` after deleting the referencing row removes the blob (`Ok(true)`).
9. `store_attach_missing_file_fails_cleanly` — passes a non-existent path, asserts error returned and `list_attachments_for_item` remains empty.

Verification commands expected to pass with zero errors:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] `crates/secondbrain-core/Cargo.toml` adds only approved permissive crates (`rusqlite` with `bundled`, `sha2`, `uuid`, `chrono`), and `DEPENDENCIES.md` records their exact `Cargo.lock` versions, SPDX licenses, and purposes.
- [ ] `Store::open` enables WAL mode, `foreign_keys = ON`, `busy_timeout = 5000`, `synchronous = NORMAL`, and applies versioned migrations atomically.
- [ ] Migration `0001_initial_schema` creates all 8 core tables (`categories`, `items`, `booking_fields`, `attachments`, `reminders`, `chunks`, `embeddings`, `classification_preferences`) and indexes.
- [ ] Attachment ingestion copies (never moves) files into `<attachments_dir>/<sha256[0..2]>/<sha256>` with SHA-256 deduplication and strict hex path validation.
- [ ] Deleting attachment or item records never silently deletes blob files; explicit cleanup requires `confirm = true` and zero DB references.
- [ ] Zero network calls, zero `todo!()`/`unimplemented!()`, zero forbidden app names, English only.
- [ ] All 9 integration tests plus existing unit tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Single conventional commit on `main`.
