# CARD-08: Data Safety — Export & Import Round-Trip

## Goal

Implement full local backup export (`export.json` + content-addressed `attachments/` copy) and transactional, SHA-256-verified import round-trip (`transfer` module), plus an explicit `confirm` guard on attachment record deletion — with zero new crates.

## Checklist Mapping

- `ROADMAP.md` row **10**: Data safety: export & import round-trip (`CARD-08`).

## Concrete Behavior & API/Schema Contract

### 1. Delete Confirmation Guard (`crates/secondbrain-core/src/store/mod.rs`)

Update `Store::delete_attachment_record` signature to require explicit confirmation:

- `pub fn delete_attachment_record(&self, attachment_id: &str, confirm: bool) -> Result<Attachment>`:
  - If `!confirm`, returns `Err(SecondBrainError::Config("deletion requires explicit confirmation".to_string()))` without modifying the DB or disk.
  - If `confirm`, deletes **only** the DB row and returns the deleted `Attachment` (`NotFound` if missing).
  - Never deletes the underlying blob file on disk (blob cleanup remains gated behind `remove_unreferenced_blob(sha256, confirm: true)`).

Update any existing call site in `crates/secondbrain-core/tests/store_integration.rs` to pass `true`.

### 2. `transfer` Module (`crates/secondbrain-core/src/transfer/mod.rs`)

Export `pub mod transfer;` from `crates/secondbrain-core/src/lib.rs`:

- Constants:
  - `pub const EXPORT_FORMAT_VERSION: u32 = 1;`
  - `pub const EXPORT_MANIFEST_FILENAME: &str = "export.json";`
- Serializable manifest (`#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]`):
  - `ExportManifest`:
    - `pub format_version: u32`
    - `pub app_version: String`
    - `pub schema_version: i64`
    - `pub exported_at: String` (RFC 3339 UTC)
    - `pub categories: Vec<ExportCategory>`
    - `pub items: Vec<ExportItem>`
    - `pub booking_fields: Vec<ExportBookingFields>`
    - `pub attachments: Vec<ExportAttachment>`
    - `pub reminders: Vec<ExportReminder>`
    - `pub chunks: Vec<ExportChunk>`
    - `pub embeddings: Vec<ExportEmbedding>` (`chunk_id`, `model`, `dim`, `vector: Vec<f32>`)
    - `pub classification_preferences: Vec<ExportPreference>`
- Summaries (`#[derive(Debug, Clone, Default, PartialEq, Eq)]`):
  - `ExportSummary`: `categories`, `items`, `booking_fields`, `attachments`, `blobs_copied`, `reminders`, `chunks`, `embeddings`, `classification_preferences` (all `usize`).
  - `ImportSummary`: `categories`, `items`, `booking_fields`, `attachments`, `blobs_copied`, `reminders`, `chunks`, `embeddings`, `classification_preferences` (all `usize`).
- Functions:
  - `pub fn export_backup(store: &Store, target_dir: &Path) -> Result<ExportSummary>`:
    - Creates `target_dir` and `target_dir/attachments`.
    - Reads all rows from `categories`, `items`, `booking_fields`, `attachments`, `reminders`, `chunks`, `embeddings`, `classification_preferences` in deterministic ID order.
    - Copies every unique referenced attachment blob (validating `sha256` via `validate_sha256`) from `store.get_blob_path(&sha256)` to `target_dir/attachments/<sha256[0..2]>/<sha256>` (never moves or deletes the source blob).
    - Writes `target_dir/export.json` pretty-printed and atomically (temp file + rename).
    - Returns `ExportSummary`.
  - `pub fn import_backup(store: &mut Store, source_dir: &Path) -> Result<ImportSummary>` (or `&Store` with `unchecked_transaction()` — prefer `&mut Store` for safe `conn.transaction()`):
    - Reads and parses `source_dir/export.json` (`NotFound` / `Config` error if missing or invalid JSON).
    - Validates `manifest.format_version == EXPORT_FORMAT_VERSION` (returns `Err(SecondBrainError::Config(_))` otherwise).
    - **Before mutating the database**, verifies every unique referenced blob in `source_dir/attachments/<sha256[0..2]>/<sha256>`:
      - Validates `sha256` format (blocks path traversal).
      - Confirms file exists.
      - Streams and recomputes SHA-256 of the backup blob; rejects any mismatch with `Err(SecondBrainError::Config(_))`!
    - Opens a single SQLite transaction (`BEGIN ... COMMIT`):
      - Inserts/replaces in FK-safe order: `categories` -> `items` -> `booking_fields` -> `attachments` -> `reminders` -> `chunks` -> `embeddings` -> `classification_preferences` using `INSERT OR REPLACE` (so re-importing the same backup is idempotent and existing FTS5 triggers sync automatically).
      - Commits transaction.
    - Copies verified blobs into `store.paths().attachments_dir()` (skipping blobs that already exist on disk — dedup, never overwriting).
    - Returns `ImportSummary`.

## Edge Cases

1. Missing `export.json` in `source_dir` must return an error without mutating the target store.
2. Unsupported `format_version` (e.g. `999`) must return an error without mutating the target store.
3. Tampered/corrupted blob bytes (SHA-256 mismatch) must fail import cleanly and leave target DB unchanged (zero rows committed).
4. Path-traversal `sha256` value inside a crafted `export.json` must be rejected by `validate_sha256`.
5. Re-importing the exact same backup into the same store must be idempotent (no duplicate rows, no FK errors).
6. FTS5 search (`items_fts` and `chunks_fts`) must immediately find imported items and attachment chunks via existing triggers.
7. `delete_attachment_record(id, false)` must return `Err` and leave both DB row and blob intact; `delete_attachment_record(id, true)` must remove only the DB row and leave the blob intact.
8. Exporting an empty store must succeed cleanly with zero counts and a valid `export.json`.

## Non-Goals

- No new crates added to `Cargo.toml` or `DEPENDENCIES.md`.
- No zip/tar compression wrapper in v0.0.1 (plain directory + `export.json` + `attachments/` is inspectable and resilient).
- No UI backup/restore dialog (CARD-10).

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/backup_integration.rs`:

1. `export_import_full_round_trip` — populates source store with categories, items, booking_fields, a real file attachment (plus extracted text), reminders, chunks, embeddings, and classification_preferences; exports to temp dir; imports into a brand-new empty store/dir; asserts every record matches and attachment blob bytes match identically.
2. `fts_search_works_immediately_after_import` — verifies `keyword_search` finds both an imported item body and an imported attachment chunk right after import.
3. `import_rejects_tampered_blob_without_mutating_db` — modifies one byte of an exported blob file, runs `import_backup` into an empty store, asserts error returned and target DB has 0 items / 0 categories.
4. `import_same_backup_twice_is_idempotent` — imports the same backup twice, asserts row counts and contents remain unchanged with zero duplicates.
5. `delete_attachment_record_enforces_confirm_and_preserves_blob` — calls `delete_attachment_record(id, false)` (expects error, row + blob still exist), then `delete_attachment_record(id, true)` (row deleted, blob still on disk).
6. `import_rejects_missing_manifest_and_bad_version` — verifies missing `export.json` and `format_version: 999` both fail cleanly.

Verification commands:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] `Store::delete_attachment_record(id, confirm)` enforces explicit confirmation and never deletes blob files.
- [ ] `transfer` module implements `export_backup` and `import_backup` with full manifest, SHA-256 verification before DB mutation, single-transaction import, idempotent `INSERT OR REPLACE`, and copy-only blobs.
- [ ] Zero new crates added.
- [ ] All 6 new integration tests plus existing 60 tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
