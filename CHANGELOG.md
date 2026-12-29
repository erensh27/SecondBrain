# Changelog

All notable changes to this project will be documented in this file.

The format is based on Keep a Changelog, and this project adheres to Semantic Versioning.

## [0.0.2] - 2026-12-29

### Added
- Prebuilt downloadable desktop binaries via GitHub Actions for **Windows (x64)** (`.exe` NSIS installer and `.msi`) and **Linux (x64)** (`.AppImage` and `.deb`), plus `SHA256SUMS.txt`.
- Multi-resolution SecondBrain brand icons (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`, multi-size Windows `icon.ico`).
- Deterministic zero-network local category scorer (`predict_category_local`) and `preview_category` IPC command for live category prediction while typing, honoring saved `classification_preferences`.
- `list_active_reminders` IPC command and optional `due_at` on `create_item_capture`.
- OSS `README.md` with UI/UX screenshot gallery (`docs/screenshots/`), architecture overview, keyboard shortcuts, and measured performance budget.

### Changed
- Rebuilt `ui/` (`styles.css`, `main.ts`, `capture.ts`, `format.ts`, `icons.ts`) with persistent non-destructive DOM patching (zero flicker or focus loss), instant debounced search-as-you-type with `<mark>` highlights and match-source badges (`booking`, `hybrid`, `closest`), sticky `"due now"` reminder bar (`Snooze 10m` / `Done`), animated `Ctrl+N` Capture modal, grouped `Ctrl+K` Command Palette, booking ticket strip with collapsible editor, auto-previewed attachments, inline 2-step delete confirmations, quick reminder presets (`+30m`, `+2h`, `Tomorrow`, `+1w`), full keyboard navigation (`j`/`k`, `↑`/`↓`, `/`, `Ctrl+N`, `Ctrl+K`, `Ctrl+,`, `Esc`), tuned dark/light neutral contrast, and `color-scheme` scrollbars.
- Enabled Tauri 2 bundling (`bundle.active: true`) for `deb`, `appimage`, `nsis`, and `msi`, and bumped workspace/UI versions to `0.0.2`.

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
