# ADR 0006: Structured Booking Fields and Relative Date Queries

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1 (`CARD-06` and downstream search/UI)

## Context

Users frequently save tickets, itineraries, and receipts and later look them up with compact, date-oriented queries such as `"delhi march"`, `"flight to delhi next month"`, or `"mumbai to bengaluru tomorrow"`. Pure keyword or vector search alone can miss matches or rank unrelated notes ahead of the actual booking.

## Decision

### 1. Deterministic Pure-Rust Extractor (Zero Network, Zero New Crates)

Add `crates/secondbrain-core/src/bookings/mod.rs` using only Rust `std` and already-bundled `chrono`:

- Detects booking/ticket/receipt types: `flight`, `train`, `bus`, `hotel`, `receipt`.
- Avoids false positives on ordinary notes by requiring explicit domain cues (e.g., ticket/PNR/flight/train/boarding/invoice/receipt terms) rather than matching bare city names or dates alone.
- Extracts normalized `origin`, `destination`, `travel_date` (`YYYY-MM-DD`), optional `reference_code`/`vendor`/`location`, and `raw_confidence` (`0.0..=1.0`).
- Parses common date formats deterministically: `YYYY-MM-DD`, `DD Mon YYYY`, `DD Month YYYY`, `Month DD, YYYY`, `DD/MM/YYYY` (with explicit validation via `chrono::NaiveDate`).

### 2. Schema Extension via Migration `0003_booking_fields_ext`

Extend the existing `booking_fields` table cleanly without rebuilding it:

- `ALTER TABLE booking_fields ADD COLUMN origin TEXT;`
- `ALTER TABLE booking_fields ADD COLUMN destination TEXT;`
- `ALTER TABLE booking_fields ADD COLUMN user_verified INTEGER NOT NULL DEFAULT 0;`
- `CREATE INDEX idx_booking_fields_event_date ON booking_fields(event_date);`
- `CREATE INDEX idx_booking_fields_destination ON booking_fields(destination);`

Existing columns map cleanly: `kind` = `booking_type`, `event_date` = `travel_date`, `confidence` = `raw_confidence`.

### 3. User Verification Wins Over Re-Extraction

When a user corrects any parsed field via `Store::update_booking_fields`, `user_verified` is set to `1`. Automatic re-extraction (`Store::upsert_extracted_booking_fields`) skips overwriting any row where `user_verified = 1`, ensuring manual corrections are never silently reverted.

### 4. Structured-First Query Resolution (`smart_search`)

`smart_search(store, query, query_embedding, today, options)` takes an explicit `today: NaiveDate` so relative dates (`today`, `tomorrow`, `next week`, `next month`, month names like `january` / `mar`) resolve deterministically and are 100% testable without mocking the system clock.

Resolution order:

1. **Structured booking match first:** Matches extracted `booking_fields` on parsed `booking_type`, `origin`, `destination`, and `exact_date`/`year_month` (scoring matches by number of satisfied constraints).
2. **Hybrid search second:** Runs `hybrid_search` (FTS5 + optional vector + RRF) and appends/merges remaining hits.
3. **Closest fallback when empty:** If neither structured nor hybrid search returns any hit, returns closest available items (relaxed booking match or most recent items) marked with `is_fallback: true` so the user never hits a dead-end empty screen.

## Consequences

### Positive

- Instant, offline, deterministic booking extraction and relative-date query resolution.
- Zero new crates or external dependencies.
- User corrections are durable (`user_verified = 1`).
- Structured-first queries reliably surface `"delhi march"` tickets above general notes.

### Trade-offs

- Rule-based extraction covers common English booking/receipt patterns in v0.0.1; arbitrary exotic layouts fall back to full-text/semantic search and manual field correction.
