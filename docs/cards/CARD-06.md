# CARD-06: Structured Booking & Receipt Field Extraction

## Goal

Implement deterministic pure-Rust booking/ticket/receipt field extraction (`bookings` module), durable user-verified field corrections in SQLite (`booking_fields`), and structured-first `smart_search` with deterministic relative-date resolution and closest-document fallback — with zero new crates.

## Checklist Mapping

- `ROADMAP.md` row **4b**: Structured booking & receipt fields (`CARD-06`).

## Concrete Behavior & API/Schema Contract

### 1. Migration `0003_booking_fields_ext` (`crates/secondbrain-core/src/store/migrations.rs`)

Append migration version `3`, name `"0003_booking_fields_ext"`:

```sql
ALTER TABLE booking_fields ADD COLUMN origin TEXT;
ALTER TABLE booking_fields ADD COLUMN destination TEXT;
ALTER TABLE booking_fields ADD COLUMN user_verified INTEGER NOT NULL DEFAULT 0;
CREATE INDEX idx_booking_fields_event_date ON booking_fields(event_date);
CREATE INDEX idx_booking_fields_destination ON booking_fields(destination);
```

Update existing migration-count assertions in `store_integration.rs` from `2` to `3` if present.

### 2. Store API Extensions (`crates/secondbrain-core/src/store/mod.rs`)

- Struct `BookingFields` (`#[derive(Debug, Clone, PartialEq)]`):
  - `pub id: String`
  - `pub item_id: String`
  - `pub booking_type: Option<String>` (mapped to `kind` column)
  - `pub vendor: Option<String>`
  - `pub reference_code: Option<String>`
  - `pub origin: Option<String>`
  - `pub destination: Option<String>`
  - `pub travel_date: Option<String>` (ISO `YYYY-MM-DD`, mapped to `event_date` column)
  - `pub location: Option<String>`
  - `pub amount_cents: Option<i64>`
  - `pub currency: Option<String>`
  - `pub raw_confidence: Option<f64>` (mapped to `confidence` column)
  - `pub user_verified: bool`
  - `pub created_at: String`
  - `pub updated_at: String`
- Struct `BookingFieldsPatch` (`#[derive(Debug, Clone, Default, PartialEq)]`):
  - Optional patch fields for `booking_type`, `vendor`, `reference_code`, `origin`, `destination`, `travel_date`, `location`, `amount_cents`, `currency`, `raw_confidence`.
- Methods on `Store`:
  - `get_booking_fields(&self, item_id: &str) -> Result<Option<BookingFields>>`
  - `upsert_booking_fields(&self, item_id: &str, fields: &BookingFieldsPatch, user_verified: bool) -> Result<BookingFields>`:
    - If a row exists and `!user_verified` and the existing row has `user_verified == true`, **do not overwrite** — return the existing verified row unchanged.
    - Otherwise inserts or updates the row cleanly (preserving `created_at`).
  - `update_booking_fields(&self, item_id: &str, patch: &BookingFieldsPatch) -> Result<BookingFields>`:
    - Convenience wrapper applying a user correction with `user_verified = true` (creates the row if missing, or updates specified fields on the existing row and sets `user_verified = 1`).
  - `list_all_booking_fields(&self) -> Result<Vec<BookingFields>>` ordered by `event_date ASC, item_id ASC`.

### 3. `bookings` Module (`crates/secondbrain-core/src/bookings/mod.rs`)

Export `pub mod bookings;` from `crates/secondbrain-core/src/lib.rs`:

- Types:
  - `#[derive(Debug, Clone, PartialEq)] pub struct ExtractedBooking`:
    - `pub booking_type: String` (`"flight"`, `"train"`, `"bus"`, `"hotel"`, `"receipt"`)
    - `pub origin: Option<String>`
    - `pub destination: Option<String>`
    - `pub travel_date: Option<String>` (`YYYY-MM-DD`)
    - `pub reference_code: Option<String>`
    - `pub raw_confidence: f64` (`0.0..=1.0`)
  - `#[derive(Debug, Clone, Default, PartialEq, Eq)] pub struct ParsedBookingQuery`:
    - `pub booking_type: Option<String>`
    - `pub origin: Option<String>`
    - `pub destination: Option<String>`
    - `pub exact_date: Option<NaiveDate>`
    - `pub year_month: Option<(i32, u32)>` (e.g. `(2027, 3)` for March 2027)
    - `pub date_range: Option<(NaiveDate, NaiveDate)>` (inclusive, e.g. for `next week`)
    - `pub place_terms: Vec<String>` (fallback single-place terms like `["delhi"]` in `"delhi march"`)
  - `#[derive(Debug, Clone, PartialEq)] pub struct SmartSearchHit`:
    - `pub item_id: String`
    - `pub title: String`
    - `pub category_id: Option<String>`
    - `pub score: f64`
    - `pub source: SmartMatchSource` (`StructuredBooking`, `Hybrid`, `Fallback`)
    - `pub snippet: String`
    - `pub booking: Option<BookingFields>`
    - `pub is_fallback: bool`
- Functions:
  - `extract_booking_fields(text: &str) -> Option<ExtractedBooking>`:
    - Returns `None` for ordinary notes lacking booking/ticket/receipt indicators.
    - Detects `booking_type` (`flight`, `train`, `bus`, `hotel`, `receipt`).
    - Extracts `origin` and `destination` from common patterns (e.g. `"from X to Y"`, `"X to Y"`, `"X -> Y"`, `"X - Y"` when bounded by booking context), normalizing title-casing/trimming cleanly (preserving uppercase 3-letter airport codes like `DEL`, `BOM`, `BLR`).
    - Extracts `travel_date` as ISO `YYYY-MM-DD` from common formats: `YYYY-MM-DD`, `DD Mon YYYY`, `DD Month YYYY`, `Month DD, YYYY`, `DD/MM/YYYY`.
    - Extracts optional `reference_code` (e.g. `PNR: ABC123`, `Booking Ref: XYZ789`, `Confirmation #12345`).
    - Computes `raw_confidence` in `0.0..=1.0` based on how many fields matched.
  - `parse_date_in_text(text: &str) -> Option<NaiveDate>`
  - `parse_booking_query(query: &str, today: NaiveDate) -> ParsedBookingQuery`:
    - Detects booking type keywords (`flight`, `train`, `bus`, `hotel`, `receipt`).
    - Resolves relative dates against `today`:
      - `"today"` -> `exact_date = Some(today)`
      - `"tomorrow"` -> `exact_date = Some(today + 1 day)`
      - `"next week"` -> `date_range = Some((next_monday, next_sunday))`
      - `"next month"` -> `year_month = Some((next_month_year, next_month_num))` (handles Dec -> Jan rollover cleanly)
      - Month names (`january`/`jan` .. `december`/`dec`): resolves to `today.year()` if `month >= today.month()`, otherwise rolls forward to `today.year() + 1` (or explicit 4-digit year if present in the query).
    - Parses route patterns (`"X to Y"`, `"from X to Y"`) into `origin`/`destination`, or `"to Y"` into `destination`, or remaining place tokens into `place_terms` (for compact queries like `"delhi march"`).
  - `extract_and_save_booking(store: &Store, item_id: &str, text: &str) -> Result<Option<BookingFields>>`:
    - Calls `extract_booking_fields(text)`; if `Some(b)`, saves via `store.upsert_booking_fields(item_id, &patch, false)` (respects `user_verified = true`).
  - `smart_search(store: &Store, query: &str, query_embedding: Option<&[f32]>, today: NaiveDate, options: &SearchOptions) -> Result<Vec<SmartSearchHit>>`:
    1. Parse query via `parse_booking_query(query, today)`.
    2. Match against `store.list_all_booking_fields()` first whenever the parsed query has at least one structured signal (`booking_type`, `origin`, `destination`, date/month/range, or `place_terms`).
       - Each matching booking row gets a structured match score based on matched constraints; ranked ahead of non-structured hits with `source: SmartMatchSource::StructuredBooking` and `is_fallback: false`.
    3. Merge remaining unique items from `search::hybrid_search(store, query, query_embedding, options)` with `source: SmartMatchSource::Hybrid` and `is_fallback: false`.
    4. If zero results matched in steps 2 and 3, return closest fallback items (most recent items up to `options.limit.min(5)`) with `source: SmartMatchSource::Fallback` and `is_fallback: true`.

## Edge Cases

1. Ordinary note (e.g. `"Met Alex for coffee and discussed Rust lifetimes"`) must return `None` from `extract_booking_fields`.
2. `"next month"` when `today` is December (`2026-12-28`) must roll over cleanly to `(2027, 1)`.
3. Month name in the past relative to `today` (e.g. `"january"` when `today` is `2026-12-28`) rolls forward to `(2027, 1)`.
4. Re-running `extract_and_save_booking` on an item with `user_verified == true` must preserve the user-corrected values.
5. `"delhi march"` matches a booking with `destination = "Delhi"` and `travel_date = "2027-03-14"` ahead of unrelated notes mentioning `"march"`.
6. Invalid calendar dates (e.g. `2026-02-31` or `32/13/2026`) must not panic and must be ignored.
7. Query matching nothing returns closest fallback items with `is_fallback: true` (when the store is non-empty); empty store returns `Ok(vec![])`.

## Non-Goals

- No new crates added to `Cargo.toml` or `DEPENDENCIES.md`.
- No LLM call required for booking extraction.
- No UI card/editor for booking fields (CARD-10).

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/bookings_integration.rs`:

1. `extract_train_ticket_fields` — parses `booking_type == "train"`, `origin`, `destination`, `travel_date == "2027-01-18"`, `reference_code`, and `raw_confidence > 0.5`.
2. `extract_flight_ticket_fields` — parses `booking_type == "flight"`, airport/city `origin` & `destination`, `travel_date`, from realistic text.
3. `extract_receipt_and_no_false_positive_on_ordinary_note` — detects receipt text as `"receipt"`, returns `None` on ordinary notes.
4. `smart_search_delhi_march_prioritizes_structured_booking` — creates both a Delhi March booking and an unrelated note mentioning `"march"`/`"delhi"`; asserts `"delhi march"` ranks the structured booking #1 with `SmartMatchSource::StructuredBooking` and `is_fallback == false`.
5. `smart_search_relative_next_month_and_tomorrow` — tests `"flight to delhi next month"` (including Dec -> Jan rollover) and `"mumbai to bengaluru tomorrow"` against an injected `today: NaiveDate`.
6. `user_verified_booking_fields_survive_reextraction` — corrects a field via `Store::update_booking_fields`, verifies `user_verified == true`, re-runs `extract_and_save_booking` with different text, asserts user-corrected values remain intact.
7. `smart_search_returns_fallback_when_no_exact_match` — searches a nonsense query against a populated store, asserts non-empty result with `is_fallback == true` and `SmartMatchSource::Fallback`.

Verification commands:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] Migration `0003_booking_fields_ext` adds `origin`, `destination`, `user_verified`, and indexes.
- [ ] `Store` provides `get_booking_fields`, `upsert_booking_fields`, `update_booking_fields`, and `list_all_booking_fields` preserving `user_verified = true` rows.
- [ ] `bookings` module implements `extract_booking_fields`, `parse_date_in_text`, `parse_booking_query`, `extract_and_save_booking`, and `smart_search`.
- [ ] Zero new crates added.
- [ ] All 7 new integration tests plus existing 45 tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
