# Changelog

All notable changes to this project will be documented in this file.

The format is based on Keep a Changelog, and this project adheres to Semantic Versioning.

## [0.0.1] - 2026-12-28

### Added
- Initial project ledger and two-agent loop setup (`ROADMAP.md`, `CHANGELOG.md`).
- Cargo workspace with `crates/secondbrain-core`, `AppPaths`, `SecondBrainError`, `DEPENDENCIES.md`, and `README.md` (CARD-01, `43d8679`).
- Bundled SQLite WAL store, atomic `0001_initial_schema` migrations (8 tables + indexes), content-addressed copy-only attachment storage, and item/attachment CRUD APIs (CARD-02, `8d1e614`).
- `categories.yaml` config loader/validator with ID-preserving sync, atomic `settings.json`, blocking `reqwest` OpenAI-compatible local model client with offline fallback, preference-learning category corrections, and `reclassify_all` (CARD-03, `e6b6e81`).
- Accept-all attachment ingestion with MIME detection, pure-Rust PDF text extraction (`lopdf`), `tesseract` CLI OCR with `OcrUnavailable` fallback, overlapping UTF-8-safe chunking, `256px` PNG thumbnails (`image`), and safe `open_in_os_command` (CARD-04, `14aa00e`).
- SQLite FTS5 migration `0002_fts_search` (`items_fts` + `chunks_fts` with backfill and sync triggers), pure-Rust cosine similarity over little-endian `f32` BLOBs, Reciprocal Rank Fusion (`k = 60.0`), query sanitization, match snippets, and offline-safe embedding indexing (CARD-05, `e11a210`).
- Deterministic booking/receipt field extraction (`0003_booking_fields_ext`), durable `user_verified` corrections, structured-first `smart_search` with relative-date resolution, and closest-document fallback (CARD-06, `3629c1d`).
- Pure-Rust reminders scheduling engine (`create_reminder`, `list_due_soon`, `list_due_to_fire`, `mark_reminder_fired`, `snooze_reminder`, `dismiss_reminder`, `DueNotification`) with zero migrations and zero new crates (CARD-07, `363e294`).
- Full JSON + content-addressed blob `export_backup`/`import_backup` with SHA-256 pre-verification, transactional idempotent import, and `delete_attachment_record` confirmation guard (CARD-08, `f1eab49`).
- 10k-item release performance budget benchmark (`perf_budget.rs`), 1k-item smoke test, and measured report (`docs/performance-report.md`): cold start 0.56 ms, keyword p95 1.28 ms, hybrid p95 24.79 ms, smart p95 20.51 ms, idle RSS 14.03 MB (CARD-09, `6abb892`).
- Tauri 2 desktop shell (`src-tauri/`) with `main` and `capture` windows, global shortcut, notification timer thread, system tray, `window_geometry.json` persistence, and lightweight TypeScript + Vite UI (`ui/`) with `Cmd/Ctrl-K` command palette, inline attachment previews, editable booking fields, one-click category corrections, reminders, and settings (CARD-10, `985bd91`).
- End-to-end clean-DB verification test (`crates/secondbrain-core/tests/e2e_v001_flow.rs`) and `v0.0.1` release notes (`docs/release-notes-v0.0.1.md`) (CARD-11).


### Changed
- The desktop shell is native: `crates/app` draws the window itself with
  `eframe`/`egui` and talks to `crates/secondbrain-core` through one adapter
  module. The webview shell, its `src-tauri/` crate and the `ui/` frontend build
  are removed, so no webview runtime, Node toolchain or frontend build step is
  needed to build or run v0.0.1.
- Classification falls back to the deterministic rules scorer whenever the model
  endpoint is unset or does not answer, and the UI labels every item with what
  actually decided it instead of implying a model was involved.
- The window refuses to start when the library cannot be opened, printing the
  reason and exiting with status 2 rather than running on a placeholder store.
- A second launch takes a lock under the data directory and exits, instead of
  opening a second window on the same database.

### Fixed
- Stored images are decoded from their bytes rather than their file name. A
  content-addressed blob has no extension, so the previous path could not decode
  one and showed "Image could not be decoded" instead of the picture.
