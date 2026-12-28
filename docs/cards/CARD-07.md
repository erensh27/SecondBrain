# CARD-07: Reminders & Scheduling Engine

## Goal

Implement pure-Rust reminder CRUD and deterministic scheduling logic (`reminders` module) over the existing `reminders` SQLite table — supporting due-soon queries, due-to-fire notifications, snooze (re-arming after firing), dismiss, and cascade deletion — with zero background daemon and zero new crates.

## Checklist Mapping

- `ROADMAP.md` row **6**: Reminders & scheduling engine (`CARD-07`).

## Concrete Behavior & API/Schema Contract

### 1. Schema

Uses the existing `reminders` table from migration `0001_initial_schema` (`id`, `item_id` FK `ON DELETE CASCADE`, `due_at`, `snoozed_until`, `fired_at`, `dismissed_at`, `created_at`, `updated_at`). No new migration required.

### 2. `reminders` Module (`crates/secondbrain-core/src/reminders/mod.rs`)

Export `pub mod reminders;` from `crates/secondbrain-core/src/lib.rs`:

- Constant:
  - `pub const DEFAULT_DUE_SOON_HOURS: i64 = 48;`
- Types (`#[derive(Debug, Clone, PartialEq, Eq)]`):
  - `Reminder`:
    - `pub id: String`
    - `pub item_id: String`
    - `pub due_at: String` (canonical RFC 3339 UTC)
    - `pub snoozed_until: Option<String>` (canonical RFC 3339 UTC)
    - `pub fired_at: Option<String>` (canonical RFC 3339 UTC)
    - `pub dismissed_at: Option<String>` (canonical RFC 3339 UTC)
    - `pub created_at: String`
    - `pub updated_at: String`
  - `DueNotification`:
    - `pub reminder_id: String`
    - `pub item_id: String`
    - `pub item_title: String`
    - `pub effective_due_at: String` (RFC 3339 UTC)
    - `pub is_overdue: bool`
- Helpers:
  - `pub fn normalize_rfc3339_utc(raw: &str) -> Result<String>`:
    - Parses with `chrono::DateTime::parse_from_rfc3339(raw)`.
    - Returns `Err(SecondBrainError::Config(_))` (or `InvalidPath` — prefer `Config` for invalid input format) if parsing fails.
    - Returns UTC RFC 3339 string (`dt.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, true)` or `Nanos`/`Millis` consistently so lexicographic and parsed comparisons agree — using `SecondsFormat::Secs` or parsing via `DateTime<Utc>` in scheduling logic guarantees accuracy).
  - `pub fn effective_due_at(reminder: &Reminder) -> &str`:
    - Returns `reminder.snoozed_until.as_deref().unwrap_or(&reminder.due_at)`.
  - `pub fn default_due_soon_window() -> chrono::Duration`:
    - Returns `chrono::Duration::hours(DEFAULT_DUE_SOON_HOURS)`.

### 3. Store Reminder API (`crates/secondbrain-core/src/store/mod.rs`)

All scheduling functions accept an explicit `now: DateTime<Utc>` so behavior is deterministic and testable without sleeping or mocking the system clock.

- `create_reminder(&self, item_id: &str, due_at: &str) -> Result<Reminder>`:
  - Validates `due_at` via `normalize_rfc3339_utc`.
  - Verifies `item_id` exists (`NotFound` if missing).
  - Inserts UUID v4 row and returns `Reminder`.
- `get_reminder(&self, id: &str) -> Result<Reminder>` (`NotFound` if missing).
- `list_reminders_for_item(&self, item_id: &str) -> Result<Vec<Reminder>>` ordered by effective due time ASC, `id ASC`.
- `list_due_soon(&self, now: DateTime<Utc>, window: chrono::Duration) -> Result<Vec<Reminder>>`:
  - Returns all non-dismissed reminders (`dismissed_at.is_none()`) whose `effective_due_at <= now + window` (includes overdue/due-now non-dismissed items as well as upcoming items inside the window).
  - Excludes dismissed reminders and reminders strictly beyond `now + window`.
  - Ordered by parsed `effective_due_at ASC, id ASC`.
- `list_due_to_fire(&self, now: DateTime<Utc>) -> Result<Vec<DueNotification>>`:
  - Returns all reminders where `dismissed_at.is_none() && fired_at.is_none() && parsed(effective_due_at) <= now`.
  - Joins `items.title` for `DueNotification.item_title`.
  - Sets `is_overdue = parsed(effective_due_at) < now`.
  - Ordered by parsed `effective_due_at ASC, reminder_id ASC`.
- `mark_reminder_fired(&self, id: &str, now: DateTime<Utc>) -> Result<Reminder>`:
  - Sets `fired_at = now` and `updated_at = now` (`NotFound` if missing).
- `snooze_reminder(&self, id: &str, now: DateTime<Utc>, duration: chrono::Duration) -> Result<Reminder>`:
  - Rejects non-positive `duration` (`duration <= Duration::zero()`) with an error.
  - Sets `snoozed_until = now + duration`, clears `fired_at = NULL`, updates `updated_at = now` (`NotFound` if missing).
- `dismiss_reminder(&self, id: &str, now: DateTime<Utc>) -> Result<Reminder>`:
  - Sets `dismissed_at = now` and `updated_at = now` (`NotFound` if missing).

## Edge Cases

1. Invalid RFC 3339 timestamp (e.g. `"not-a-date"` or `"2026-13-45"`) must fail cleanly on `create_reminder`.
2. Non-UTC offset RFC 3339 input (e.g. `"2027-01-01T05:30:00+05:30"`) must normalize cleanly to UTC (`"2027-01-01T00:00:00..."`).
3. Snoozing an already-fired reminder must clear `fired_at` so it appears in `list_due_to_fire` again once `now >= snoozed_until`.
4. Snoozing with zero or negative duration must return an error.
5. Dismissed reminders must not appear in `list_due_soon` or `list_due_to_fire`.
6. Deleting the parent item must cascade deletion of its reminders.
7. `effective_due_at` prefers `snoozed_until` over `due_at` whenever set.

## Non-Goals

- No new crates added to `Cargo.toml` or `DEPENDENCIES.md`.
- No background polling thread/daemon (driven by the Tauri shell timer in CARD-10).
- No OS notification dispatch (wired to `tauri-plugin-notification` in CARD-10).
- No recurring reminder rules in v0.0.1.

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/reminders_integration.rs`:

1. `reminder_create_get_list_round_trip` — creates reminders (including non-UTC RFC 3339 input normalized to UTC), fetches by ID, lists per item, verifies `effective_due_at`.
2. `list_due_soon_filters_window_and_dismissed` — verifies upcoming inside 48h window and snoozed-into-window are included; dismissed and far-future (>48h) are excluded.
3. `list_due_to_fire_and_mark_fired` — returns due-now (`is_overdue == false`) and overdue (`is_overdue == true`) `DueNotification`s with `item_title`; stops returning after `mark_reminder_fired`.
4. `snooze_clears_fired_and_refires_at_new_time` — marks a reminder fired, snoozes by 2 hours, asserts `fired_at.is_none()`, `effective_due_at` equals snoozed time, not due at `now + 1h`, due again at `now + 2h`.
5. `snooze_rejects_non_positive_duration` — asserts zero and negative durations return `Err(_)`.
6. `dismiss_suppresses_due_soon_and_firing` — dismisses a due reminder, asserts neither `list_due_soon` nor `list_due_to_fire` returns it.
7. `delete_item_cascades_to_reminders` — deletes parent item and verifies `get_reminder` returns `NotFound` and `list_reminders_for_item` is empty.
8. `create_reminder_rejects_invalid_timestamp` — asserts invalid timestamp returns `Err(_)`.

Verification commands:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] `reminders` module and `Store` reminder API match the contract above.
- [ ] Zero new crates added, zero migrations needed.
- [ ] All 8 new integration tests plus existing 52 tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
