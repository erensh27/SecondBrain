# CARD-11: End-to-End Integration Verification, Release Notes & Tag `v0.0.1`

## Goal

Verify the complete SecondBrain v0.0.1 user journey end-to-end from a brand-new empty database in a single integration test (`e2e_v001_flow.rs`), finalize `CHANGELOG.md` and `docs/release-notes-v0.0.1.md`, confirm every build/lint/test check passes across the full workspace (Rust + UI), update `ROADMAP.md`, commit cleanly on `main`, and create the annotated git tag `v0.0.1`.

## Checklist Mapping

- `ROADMAP.md` row **Done**: E2E verification, release notes & tag (`CARD-11`).

## Concrete Behavior & Deliverables

### 1. Full Clean-DB End-to-End Test (`crates/secondbrain-core/tests/e2e_v001_flow.rs`)

Single cohesive integration test `full_v001_end_to_end_flow` starting from a brand-new empty temp directory (no external network, local `TcpListener` mock HTTP server, cleaned up on exit):

1. **Bootstrap:** Resolve `AppPaths`, open `Store` (WAL, FKs ON, migrations 1–3 applied), create default `categories.yaml`, parse and sync into SQLite.
2. **Capture a thought:** Create a note item via `Store::create_item`.
3. **Classify & correct:** Call `ModelClient::classify_item` against the local mock `/v1/chat/completions` server, verify one valid configured category + confidence assigned; update item; run `Store::correct_item_category` to a different category and assert `category_confidence == 1.0` and a preference row is recorded in `classification_preferences`.
4. **Ingest randomly-named PDF ticket:** Generate a real PDF via `lopdf` named `scan_847291.pdf` containing `"Train Ticket Origin: Mumbai Destination: Delhi Date: 2027-01-15"`; ingest with `extract::ingest_attachment` (assert original file untouched, text extracted, chunks stored); run `bookings::extract_and_save_booking` and verify `booking_fields` (`booking_type == "train"`, `origin`, `destination`, `travel_date == "2027-01-15"`).
5. **Find ticket by description:**
   - Assert `keyword_search` for `"train ticket delhi january"` surfaces the ticket item (or `"train ticket delhi"` matching the extracted PDF content).
   - Assert `smart_search` for `"delhi next month"` with `today = 2026-12-28` ranks the ticket item #1 as `SmartMatchSource::StructuredBooking` with `is_fallback == false`.
6. **Semantic & Hybrid RRF:** Store deterministic `f32` embeddings via `upsert_chunk_embedding`, verify `hybrid_search` surfaces a `MatchReason::Hybrid` hit with both `keyword_rank` and `semantic_rank` populated.
7. **Reminder lifecycle:** Create a reminder on the ticket item, verify `list_due_soon` includes it, advance `now` to due time, verify `list_due_to_fire` returns a `DueNotification` with `item_title`, call `mark_reminder_fired`, verify no longer due, call `snooze_reminder` (+2h), verify `fired_at.is_none()` and re-fires at `now + 2h`.
8. **Export & import round-trip:** Call `export_backup` to a temp backup directory; open a **second** brand-new empty `Store` in a second temp directory; call `import_backup`; assert categories, items, booking fields, reminder, attachment metadata, and byte-for-byte attachment SHA-256 match identically; assert `keyword_search` and `smart_search` immediately find the ticket in the restored store.

### 2. Finalize `CHANGELOG.md`

- Promote `[Unreleased]` entries to `[0.0.1] - 2026-12-28` in Keep a Changelog format.
- Keep concise, English-only, zero forbidden app names.

### 3. Release Notes (`docs/release-notes-v0.0.1.md`)

- Crisp English summary of what ships in `v0.0.1` (workspace/store, categories & local model client, extraction/OCR/thumbnails, hybrid search & RRF, booking fields & relative dates, reminders engine, JSON+blob backup/import, Tauri 2 + TypeScript/Vite desktop shell).
- Include the exact measured performance table from `docs/performance-report.md`.
- Include an honest **Environment & Verification Notes** section stating that interactive GUI window-open latency (`< 100 ms`) and a screen-recorded desktop walkthrough could not be captured on this headless Linux VM (no display server), while all Rust/Tauri builds, TypeScript builds, unit tests, integration tests, and 10k-item release benchmarks passed cleanly.

### 4. Final Verification Gate

All four commands must succeed with zero errors/warnings:

- `npm --prefix ui run build`
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo build --workspace`

### 5. Roadmap, Commit & Annotated Tag

- Update `ROADMAP.md` marking `CARD-11` DONE (commit filled in or updated cleanly).
- Commit cleanly on `main` using a conventional commit message (e.g., `chore(release): verify v0.0.1 e2e flow, update changelog, and add release notes`).
- Create annotated git tag: `git tag -a v0.0.1 -m "SecondBrain v0.0.1"`.
- Do **not** force-push or push unprompted; report remote status accurately.

## Non-Goals

- No new features or product refactors.
- No new crates or npm packages.
- No faked GUI screenshots or fabricated latency numbers.

## Definition of Done

- [ ] `crates/secondbrain-core/tests/e2e_v001_flow.rs` passes cleanly from an empty temp DB.
- [ ] `CHANGELOG.md` finalized for `[0.0.1] - 2026-12-28`.
- [ ] `docs/release-notes-v0.0.1.md` written with exact measured benchmarks and honest headless VM note.
- [ ] `npm --prefix ui run build`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo build --workspace` all pass.
- [ ] Annotated tag `v0.0.1` exists on `main` with clean working tree.
- [ ] Zero forbidden app names, zero placeholders, English only.
