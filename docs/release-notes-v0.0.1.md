# SecondBrain v0.0.1 Release Notes

**Release Date:** 2026-12-28

SecondBrain `v0.0.1` is a local-first personal knowledge capture, search, and reminder desktop application built in Rust (`secondbrain-core` + Tauri 2) with a lightweight TypeScript + Vite rendering surface. No Node, Python, or JVM runtime is shipped in the application binary.

## What's Included

- **Local Store & Migrations (`CARD-01`, `CARD-02`):** Bundled SQLite in WAL mode with foreign keys enabled, atomic versioned schema migrations (`0001_initial_schema`, `0002_fts_search`, `0003_booking_fields_ext`), content-addressed copy-only attachment storage (`<attachments_dir>/<sha256[0..2]>/<sha256>`), and strict SHA-256 path validation.
- **Categories, Settings & Local Model Client (`CARD-03`):** User-editable `categories.yaml` with non-overwriting default creation and ID-preserving SQLite sync, atomic `settings.json` with redacted `api_key`, blocking OpenAI-compatible local model client with graceful offline degradation, preference-learning category corrections, and `reclassify_all`.
- **Attachment Ingestion, PDF/OCR & Thumbnails (`CARD-04`):** Accept-all attachment ingestion with extension and magic-byte MIME sniffing, HTML stripping, pure-Rust PDF text extraction (`lopdf`), direct `tesseract` CLI OCR (with `OcrUnavailable` fallback), overlapping UTF-8-safe chunking, `256px` PNG thumbnails (`image`), and safe OS open-command builder.
- **Hybrid Search & RRF (`CARD-05`):** SQLite FTS5 keyword search across both items and extracted attachment chunks (`items_fts` + `chunks_fts`), pure-Rust cosine similarity over little-endian `f32` embedding BLOBs, Reciprocal Rank Fusion (`k = 60.0`), safe query sanitization, match snippets, and offline keyword-only fallback.
- **Structured Booking & Receipt Extraction (`CARD-06`):** Deterministic pure-Rust extractor for travel tickets and receipts, durable `user_verified` corrections, and structured-first `smart_search` with relative-date resolution (`today`, `tomorrow`, `next week`, `next month`, month rollover) and closest-document fallback.
- **Reminders & Scheduling Engine (`CARD-07`):** Pure-Rust reminder CRUD with RFC 3339 UTC normalization, due-soon lookahead queries, due-to-fire notifications, snooze (re-arming after firing), dismiss, and cascade deletion.
- **Data Safety: Export & Import Round-Trip (`CARD-08`):** Full `export.json` + content-addressed blob backup export and SHA-256 pre-verified, transactional, idempotent import, plus explicit confirmation guard on attachment record deletion.
- **Desktop Shell & Calm Keyboard-First UI (`CARD-10`):** Tauri 2 desktop host (`src-tauri/`) with `main` and always-on-top `capture` windows, global shortcut (`CmdOrCtrl+Shift+Space`), system tray, in-process reminder notification timer, `window_geometry.json` persistence, dark-first neutral design system with light mode toggle, `Cmd/Ctrl-K` command palette, inline attachment previews, editable booking fields, and settings.
- **End-to-End Verification (`CARD-11`):** Clean-DB integration test (`crates/secondbrain-core/tests/e2e_v001_flow.rs`) verifying the full capture → classify/correct → PDF ingest → booking extract → keyword/smart/hybrid search → reminder fire/snooze → export/import round-trip flow with zero external network access.

## Performance Budgets (Measured on 10,000 Items)

Measured on Linux `6.18.65` (4 CPU cores, `rustc 1.100.0`, `--release`) against `10,000` items, `250` `booking_fields` rows, and `10,000` chunks with `64`-dim `f32` embeddings (`docs/performance-report.md`):

| Metric | Budget | Measured | Status |
| --- | --- | --- | --- |
| Cold start (`AppPaths::resolve` + `Store::open`) | `< 400 ms` | `0.56 ms` | PASS |
| `keyword_search` (p50 / p95 / max) | `p95 < 50 ms` | `1.17 / 1.28 / 1.51 ms` | PASS |
| `hybrid_search` (p50 / p95 / max) | `p95 < 50 ms` | `22.81 / 24.79 / 26.36 ms` | PASS |
| `smart_search` (p50 / p95 / max) | `p95 < 50 ms` | `18.72 / 20.51 / 21.12 ms` | PASS |
| Idle RSS (`VmRSS`) | `< 150 MB` | `14.03 MB` | PASS |

## Environment & Verification Notes

- All verification commands pass cleanly on this Linux host (`npm --prefix ui run build`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo build --workspace`).
- **Headless VM limitation:** Interactive GUI capture-window open latency (`< 100 ms`), visual screenshots, and a screen-recorded desktop walkthrough could not be captured on this headless Linux VM without a display server. Those checks require a desktop session (X11/Wayland).
- All dependencies are permissively licensed and tracked in `DEPENDENCIES.md`.
