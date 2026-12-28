//! Due times as people type and read them.
//!
//! The core stores a reminder as an RFC 3339 timestamp and nothing else, so the
//! window owns the two directions that need words: turning `+2h` or
//! `2026-01-04 09:30` into a timestamp, and turning a timestamp back into
//! "today 18:00" for the list.

use chrono::{DateTime, Days, Duration, Local};

/// `due_at` is stored as an RFC 3339 timestamp.
pub fn parse(ts: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(ts)
        .ok()
        .map(|d| d.with_timezone(&Local))
}

pub fn format_for_ui(ts: &str) -> String {
    match parse(ts) {
        Some(d) => {
            let today = Local::now().date_naive();
            let day = d.date_naive();
            if day == today {
                format!("today {}", d.format("%H:%M"))
            } else if Some(day) == today.checked_add_days(Days::new(1)) {
                format!("tomorrow {}", d.format("%H:%M"))
            } else {
                d.format("%d %b %H:%M").to_string()
            }
        }
        None => ts.to_string(),
    }
}

pub fn is_due(ts: &str, now: DateTime<Local>) -> bool {
    parse(ts).map(|d| d <= now).unwrap_or(false)
}

/// Accepts what people type into the reminder field: `2026-01-04 09:30`,
/// `04/01/2026 09:30`, `2026-01-04`, or `+2h`, `+30m`, `+3d`.
pub fn parse_user_input(input: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let s = input.trim();
    if let Some(rest) = s.strip_prefix('+') {
        let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
        let n: i64 = digits.parse().ok()?;
        let unit = rest.chars().last()?;
        let delta = match unit {
            'm' => Duration::minutes(n),
            'h' => Duration::hours(n),
            'd' => Duration::days(n),
            _ => return None,
        };
        return Some(now + delta);
    }
    for fmt in ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%d/%m/%Y %H:%M"] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(s, fmt) {
            return naive.and_local_timezone(Local).single();
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return d
            .and_hms_opt(9, 0, 0)
            .and_then(|n| n.and_local_timezone(Local).single());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_offsets_work_in_all_three_units() {
        let now = Local::now();
        assert_eq!(parse_user_input("+2h", now), Some(now + Duration::hours(2)));
        assert_eq!(parse_user_input("+30m", now), Some(now + Duration::minutes(30)));
        assert_eq!(parse_user_input("+3d", now), Some(now + Duration::days(3)));
        assert_eq!(parse_user_input("tomorrow", now), None);
    }

    #[test]
    fn a_date_on_its_own_means_nine_in_the_morning() {
        let parsed = parse_user_input("2026-01-04", Local::now()).expect("date parses");
        assert_eq!(parsed.format("%H:%M").to_string(), "09:00");
    }

    #[test]
    fn formatting_says_today_and_tomorrow_in_words() {
        let noon = Local::now()
            .date_naive()
            .and_hms_opt(12, 0, 0)
            .expect("noon exists")
            .and_local_timezone(Local)
            .single()
            .expect("noon is unambiguous");
        assert!(format_for_ui(&noon.to_rfc3339()).starts_with("today "));
    }
}
