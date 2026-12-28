//! Reminder types and deterministic RFC 3339 UTC scheduling helpers.

use chrono::{DateTime, Duration, SecondsFormat, Utc};

use crate::error::{Result, SecondBrainError};

/// Default lookahead window (in hours) for due-soon reminder queries.
pub const DEFAULT_DUE_SOON_HOURS: i64 = 48;

/// A scheduled reminder linked to an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: String,
    pub item_id: String,
    pub due_at: String,
    pub snoozed_until: Option<String>,
    pub fired_at: Option<String>,
    pub dismissed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Notification payload produced for reminders ready to fire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueNotification {
    pub reminder_id: String,
    pub item_id: String,
    pub item_title: String,
    pub effective_due_at: String,
    pub is_overdue: bool,
}

/// Parses an RFC 3339 timestamp and normalizes it to canonical UTC RFC 3339 format.
pub fn normalize_rfc3339_utc(raw: &str) -> Result<String> {
    let dt = DateTime::parse_from_rfc3339(raw)
        .map_err(|err| SecondBrainError::Config(format!("invalid RFC 3339 timestamp '{raw}': {err}")))?;
    Ok(dt.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Returns the effective due timestamp, preferring `snoozed_until` over `due_at`.
pub fn effective_due_at(reminder: &Reminder) -> &str {
    reminder.snoozed_until.as_deref().unwrap_or(&reminder.due_at)
}

/// Returns the default due-soon lookahead window (`48` hours).
pub fn default_due_soon_window() -> Duration {
    Duration::hours(DEFAULT_DUE_SOON_HOURS)
}
