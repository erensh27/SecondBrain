# ADR 0004: Text Extraction, OCR, Chunking, and Thumbnails

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1 (`CARD-04` and downstream indexing/preview)

## Context

SecondBrain accepts arbitrary files from the user — plain text, markdown, HTML, PDFs, screenshots, photos, and unknown binary formats. To make their contents searchable and previewable without bundling heavy runtimes or failing ingestion:

1. No file type may ever be rejected on capture.
2. Text extraction must work reliably offline and locally.
3. External tool invocation (OCR, opening files in the OS) must never use shell interpolation.
4. Generated chunks must be deterministic and ready for both lexical and vector indexing (CARD-05).

## Decision

### 1. Accept-All Ingestion with Best-Effort Extraction

Attachments are always copied into the content-addressed store first (via CARD-02's `Store::attach_file_copy`). Extraction is strictly a follow-on step that returns an explicit `ExtractionStatus` rather than failing the attachment write:

- `Extracted { chars: usize }` — text extracted and saved to `attachments.extracted_text` and `chunks`.
- `Empty` — file format is supported, but yielded no non-whitespace text.
- `OcrUnavailable { reason: String }` — image format requires OCR, but `tesseract` is not available on `PATH`.
- `Unsupported` — binary/unknown format stored intact with no text extractor applicable.

### 2. MIME Detection

Detect MIME type using lowercase file extension mapping first, falling back to simple magic-byte signatures for common binary formats (`%PDF-`, PNG, JPEG, GIF, WebP). Unknown files default to `application/octet-stream`.

### 3. Pure-Rust PDF Extraction (`lopdf`)

Use `lopdf` (MIT) to extract text layers from PDF documents in pure Rust without shipping native PDFium binaries. For PDFs that contain only scanned images (no text layer), return `ExtractionStatus::Empty`.

### 4. Local OCR via `tesseract` CLI

For image formats (`image/png`, `image/jpeg`, `image/tiff`, `image/bmp`, `image/webp`), invoke `tesseract <blob_path> stdout` directly via `std::process::Command` (no shell). If `tesseract` is missing (`ErrorKind::NotFound`), return `ExtractionStatus::OcrUnavailable { reason }` cleanly rather than erroring out.

### 5. Deterministic Overlapping Chunking

`chunk_text(text: &str, max_chars: usize, overlap_chars: usize) -> Vec<String>` splits extracted text deterministically using character boundaries (respecting UTF-8 char boundaries and preferring whitespace breaks when possible). Whitespace-only input returns an empty `Vec`. Chunks are persisted in `chunks` linked to `item_id` and `attachment_id`, replacing any prior chunks for that attachment inside a transaction on re-extraction.

### 6. Compact PNG Thumbnails (`image`)

Use the `image` crate (MIT OR Apache-2.0) to generate aspect-preserving PNG thumbnails capped at `256px` on the longest side, saved to `<data_dir>/thumbnails/<sha256>.png`. Thumbnail generation is best-effort and non-fatal: unsupported/corrupt images leave ingestion intact.

### 7. Safe OS Open Command Builder

Provide `open_in_os_command(path: &Path) -> Result<std::process::Command>` returning a command descriptor (`xdg-open` on Linux, `open` on macOS, `cmd /C start ""` on Windows) without invoking a shell for argument interpolation. Validates the path exists on disk before returning the command.

### 8. Permissive Crates Added for CARD-04

- `lopdf` — MIT
- `image` (minimal codecs: `png`, `jpeg`, `gif`, `bmp`, `tiff`, `webp`) — MIT OR Apache-2.0

Exact resolved versions from `Cargo.lock` must be recorded in `DEPENDENCIES.md`.

## Consequences

### Positive

- Zero rejected files; original files untouched.
- Pure-Rust PDF extraction and image thumbnails with no bundled scripting runtimes.
- Real OCR when `tesseract-ocr` is present on the host, graceful degradation when absent.
- Safe command construction without shell injection risk.

### Trade-offs

- Scanned-image PDFs without a text layer yield `Empty` in v0.0.1 (page rasterization + OCR can be added in a future release).
- OCR accuracy depends on the host's installed `tesseract` language data.
