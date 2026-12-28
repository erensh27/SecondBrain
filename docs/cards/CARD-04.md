# CARD-04: Attachment Ingestion, Text Extraction & OCR

## Goal

Implement accept-all attachment ingestion with MIME detection, text extraction (plain text, HTML-stripped, pure-Rust PDF via `lopdf`, and local `tesseract` OCR with graceful unavailability fallback), deterministic overlapping text chunking persisted to SQLite, compact PNG thumbnail generation for images, and a safe OS open-command builder.

## Checklist Mapping

- `ROADMAP.md` rows **4 (extract) & 5**: Attachments, text extraction & OCR (`CARD-04`).

## Concrete Behavior & API/Schema Contract

### 1. Dependencies (`crates/secondbrain-core/Cargo.toml` and `DEPENDENCIES.md`)

- `lopdf` (MIT) — pure-Rust PDF text extraction and PDF generation for tests.
- `image` with `default-features = false, features = ["png", "jpeg", "gif", "bmp", "tiff", "webp"]` (MIT OR Apache-2.0) — decoding images and writing compact PNG thumbnails.

Record exact `Cargo.lock` versions, SPDX license identifiers, and purposes in `DEPENDENCIES.md`.

### 2. `AppPaths` Extension (`crates/secondbrain-core/src/app_paths.rs`)

- Add `pub fn thumbnails_dir(&self) -> PathBuf` returning `self.data_dir.join("thumbnails")`.
- Ensure `ensure_dirs()` also creates `self.thumbnails_dir()`.

### 3. `Store` Extensions (`crates/secondbrain-core/src/store/mod.rs`)

- Struct `Chunk` (`#[derive(Debug, Clone, PartialEq, Eq)]`):
  - `id: String`, `item_id: String`, `attachment_id: Option<String>`, `chunk_index: usize`, `content: String`.
- Methods:
  - `set_attachment_extracted_text(&self, attachment_id: &str, text: Option<&str>) -> Result<()>` (returns `NotFound` if attachment missing).
  - `replace_attachment_chunks(&self, item_id: &str, attachment_id: &str, chunks: &[String]) -> Result<Vec<Chunk>>`:
    - Runs in a transaction: deletes existing rows in `chunks` where `attachment_id = ?1`, inserts each chunk with sequential `chunk_index` (`0, 1, 2, ...`) and UUID v4 `id`.
  - `list_chunks_for_item(&self, item_id: &str) -> Result<Vec<Chunk>>` ordered by `attachment_id ASC, chunk_index ASC`.
  - `list_chunks_for_attachment(&self, attachment_id: &str) -> Result<Vec<Chunk>>` ordered by `chunk_index ASC`.

### 4. `extract` Module (`crates/secondbrain-core/src/extract/mod.rs`)

Export `pub mod extract;` from `crates/secondbrain-core/src/lib.rs`:

- Constants:
  - `DEFAULT_CHUNK_MAX_CHARS: usize = 800;`
  - `DEFAULT_CHUNK_OVERLAP_CHARS: usize = 120;`
  - `DEFAULT_THUMBNAIL_MAX_DIM: u32 = 256;`
- Types:
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum ExtractionStatus`:
    - `Extracted { chars: usize }`
    - `Empty`
    - `OcrUnavailable { reason: String }`
    - `Unsupported`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct IngestResult`:
    - `pub attachment: Attachment`
    - `pub extraction: ExtractionStatus`
    - `pub chunk_count: usize`
    - `pub thumbnail_path: Option<PathBuf>`
- Functions:
  - `detect_mime_type(path: &Path, header: &[u8]) -> &'static str`
    - Checks lowercase extension first (`.txt`, `.md`, `.markdown`, `.json`, `.csv`, `.html`, `.htm`, `.rs`, `.ts`, `.js`, `.py`, `.yaml`, `.yml`, `.toml`, `.xml`, `.log`, `.pdf`, `.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`, `.bmp`, `.tif`, `.tiff`).
    - Falls back to magic bytes for `%PDF-`, PNG (`\x89PNG\r\n\x1a\n`), JPEG (`\xFF\xD8\xFF`), GIF (`GIF87a`/`GIF89a`), and WebP (`RIFF....WEBP`).
    - Defaults to `"application/octet-stream"`.
  - `strip_html_tags(input: &str) -> String`
    - Removes `<script>...</script>`, `<style>...</style>`, and HTML tags (`<...>`), collapsing excessive whitespace.
  - `chunk_text(text: &str, max_chars: usize, overlap_chars: usize) -> Vec<String>`
    - Validates `max_chars > 0` and clamps `overlap_chars < max_chars` (or treats `overlap >= max_chars` as `max_chars / 4`).
    - Splits deterministically on UTF-8 char boundaries (preferring whitespace breaks inside the last quarter of the window).
    - Skips whitespace-only chunks.
  - `extract_pdf_text(path: &Path) -> Result<String>`
    - Uses `lopdf::Document::load(path)` and extracts text across all pages in ascending page number order.
  - `run_tesseract_ocr(path: &Path) -> std::result::Result<String, ExtractionStatus>`
    - Runs `Command::new("tesseract").arg(path).arg("stdout")` (no shell).
    - If spawning fails with `io::ErrorKind::NotFound`, returns `Err(ExtractionStatus::OcrUnavailable { reason })`.
    - If non-zero exit or spawn error, returns `Err(ExtractionStatus::OcrUnavailable { reason })` with stderr summary.
  - `generate_thumbnail(source_path: &Path, thumbnails_dir: &Path, sha256: &str, max_dim: u32) -> Result<Option<PathBuf>>`
    - Validates `sha256` via `store::attachments::validate_sha256`.
    - Writes PNG thumbnail preserving aspect ratio (max width/height = `max_dim`) to `<thumbnails_dir>/<sha256>.png`.
    - If thumbnail already exists, returns `Ok(Some(path))` without regenerating.
    - If image decoding fails, returns `Ok(None)` (non-fatal).
  - `ingest_attachment(store: &Store, item_id: &str, source_path: &Path) -> Result<IngestResult>`
    - Reads up to 64 header bytes for MIME sniffing.
    - Calls `store.attach_file_copy(item_id, source_path, mime_type)?` (never rejects unknown file types, never moves original).
    - Resolves blob path via `store.get_blob_path(&attachment.sha256)?`.
    - Extracts text based on `mime_type`:
      - Text-like (`text/*`, `application/json`, `application/xml`, `application/toml`, `application/x-yaml`): UTF-8 lossy read (`strip_html_tags` for `text/html`).
      - `application/pdf`: `extract_pdf_text(&blob_path)`.
      - Image (`image/png`, `image/jpeg`, `image/tiff`, `image/bmp`, `image/webp`): `run_tesseract_ocr(&blob_path)` and best-effort `generate_thumbnail(...)`.
      - `image/gif`: `ExtractionStatus::Unsupported` for OCR, still attempts thumbnail.
      - Any other format: `ExtractionStatus::Unsupported`.
    - If extracted text is non-empty after trim: saves `extracted_text` onto the `attachments` row, chunks with `chunk_text`, persists via `replace_attachment_chunks`, returns `Extracted { chars }`.
    - If extracted text is empty/whitespace: returns `Empty` with `chunk_count = 0`.
  - `open_in_os_command(path: &Path) -> Result<std::process::Command>`
    - Returns `Err(SecondBrainError::NotFound(_))` if `!path.exists()`.
    - Linux/other Unix: `Command::new("xdg-open")` with `arg(path)`.
    - macOS: `Command::new("open")` with `arg(path)`.
    - Windows: `Command::new("cmd")` with args `["/C", "start", ""]` and `arg(path)`.
    - No shell interpolation.

## Edge Cases

1. Unknown extension and unknown binary bytes (`.bin`, `.xyz`) must be stored cleanly with `mime_type = "application/octet-stream"`, `ExtractionStatus::Unsupported`, and `chunk_count = 0`.
2. Magic-byte detection overrides missing/wrong extension (e.g. a PDF saved as `mystery.dat` is detected as `application/pdf`).
3. HTML extraction strips `<script>` and `<style>` blocks as well as tags.
4. `chunk_text` handles multi-byte UTF-8 characters without panicking on byte-boundary slicing.
5. `tesseract` missing on `PATH` returns `ExtractionStatus::OcrUnavailable` without failing `ingest_attachment`.
6. Corrupt image file with `.png` extension still attaches cleanly; thumbnail returns `None` non-fatally.
7. `open_in_os_command` rejects a non-existent path with `Err(SecondBrainError::NotFound(_))`.
8. Re-extracting chunks for the same attachment replaces old chunks instead of duplicating them.

## Non-Goals

- No vector embeddings or FTS5 search indexing (CARD-05).
- No booking/receipt field parsing (CARD-06).
- No PDF page rasterization for image-only PDFs in v0.0.1.
- No UI preview panel (CARD-10).

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/extraction_integration.rs`:

1. `detect_mime_by_extension_and_magic_bytes` — checks text/markdown/json/pdf/png extensions and magic bytes on extensionless/misnamed buffers (`%PDF-`, PNG, JPEG, GIF, WebP), plus unknown binary fallback.
2. `chunk_text_overlaps_and_handles_utf8` — verifies deterministic chunking, overlap continuity, whitespace-only input returns empty, and multi-byte UTF-8 does not panic.
3. `ingest_plain_text_and_html_stores_extracted_text_and_chunks` — ingests real `.txt` and `.html` files (with `<script>` tag), verifies `extracted_text` saved, HTML tags/script stripped, chunks persisted in `chunks`, and originals untouched.
4. `ingest_pdf_extracts_text_and_chunks` — generates a real PDF programmatically via `lopdf` containing `"train ticket delhi january"`, ingests it, asserts extracted text contains `"train ticket delhi january"`, status is `Extracted`, and chunks are persisted.
5. `ingest_image_creates_thumbnail_and_runs_ocr_or_reports_unavailable` — generates a valid PNG image with clear block text `"TRAIN TICKET DELHI"` using `image`, ingests it, asserts thumbnail PNG exists at `<thumbnails_dir>/<sha256>.png` with dimensions `<= 256`; if `tesseract` is installed, asserts OCR succeeds (`Extracted` or `Empty` with real execution and non-error); also verifies `run_tesseract_ocr` never panics.
6. `ingest_arbitrary_binary_accepted_cleanly` — ingests a `.bin` file with random/arbitrary bytes, asserts attachment stored, blob matches bytes, status is `Unsupported`, `chunk_count == 0`, original untouched.
7. `open_in_os_command_builds_platform_command_and_checks_existence` — asserts existing path returns a valid `Command` with program `xdg-open` (Linux) / `open` (macOS) / `cmd` (Windows) and the exact path arg; missing path returns `Err(SecondBrainError::NotFound(_))`.
8. `replace_attachment_chunks_is_idempotent` — replaces chunks twice for the same attachment and verifies no stale/duplicate rows remain.

Verification commands:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] `lopdf` and `image` (minimal codecs) added and recorded with exact `Cargo.lock` versions and permissive SPDX licenses in `DEPENDENCIES.md`.
- [ ] `AppPaths::thumbnails_dir()` and `Store` chunk/extracted-text helpers implemented.
- [ ] `extract` module handles accept-all ingestion, MIME sniffing, HTML stripping, PDF extraction, `tesseract` OCR (with `OcrUnavailable` fallback), chunking, thumbnails, and safe `open_in_os_command`.
- [ ] All 8 new integration tests plus existing 28 tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero shell interpolation, zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
