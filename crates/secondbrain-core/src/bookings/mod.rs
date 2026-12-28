//! Deterministic booking/ticket/receipt field extraction and structured-first queries.

use std::cmp::Ordering;
use std::collections::HashSet;

use chrono::{Datelike, Duration, NaiveDate};

use crate::error::Result;
use crate::search::{hybrid_search, SearchOptions};
use crate::store::{BookingFields, BookingFieldsPatch, Store};

/// Structured fields extracted deterministically from booking or receipt text.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedBooking {
    pub booking_type: String,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub travel_date: Option<String>,
    pub reference_code: Option<String>,
    pub raw_confidence: f64,
}

/// Structured query constraints parsed from a natural-language search query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedBookingQuery {
    pub booking_type: Option<String>,
    pub origin: Option<String>,
    pub destination: Option<String>,
    pub exact_date: Option<NaiveDate>,
    pub year_month: Option<(i32, u32)>,
    pub date_range: Option<(NaiveDate, NaiveDate)>,
    pub place_terms: Vec<String>,
}

/// Origin of a [`SmartSearchHit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartMatchSource {
    StructuredBooking,
    Hybrid,
    Fallback,
}

/// Result returned by [`smart_search`].
#[derive(Debug, Clone, PartialEq)]
pub struct SmartSearchHit {
    pub item_id: String,
    pub title: String,
    pub category_id: Option<String>,
    pub score: f64,
    pub source: SmartMatchSource,
    pub snippet: String,
    pub booking: Option<BookingFields>,
    pub is_fallback: bool,
}

/// Extracts structured booking or receipt fields from plain text.
///
/// Returns `None` for ordinary notes lacking booking/ticket/receipt indicators.
pub fn extract_booking_fields(text: &str) -> Option<ExtractedBooking> {
    let booking_type = detect_booking_type(text)?;
    let (origin, destination) = extract_route(text);
    let travel_date = parse_date_in_text(text).map(|d| d.format("%Y-%m-%d").to_string());
    let reference_code = extract_reference_code(text);

    let mut score = 0.35f64;
    if origin.is_some() {
        score += 0.15;
    }
    if destination.is_some() {
        score += 0.15;
    }
    if travel_date.is_some() {
        score += 0.2;
    }
    if reference_code.is_some() {
        score += 0.15;
    }

    Some(ExtractedBooking {
        booking_type,
        origin,
        destination,
        travel_date,
        reference_code,
        raw_confidence: score.min(1.0),
    })
}

/// Parses the first valid calendar date found in `text`.
///
/// Supports `YYYY-MM-DD`, `DD Mon YYYY`, `DD Month YYYY`, `Month DD, YYYY`, and `DD/MM/YYYY`.
pub fn parse_date_in_text(text: &str) -> Option<NaiveDate> {
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '|'))
        .filter(|t| !t.is_empty())
        .collect();

    // Pass 1: single-token ISO (YYYY-MM-DD) or DD/MM/YYYY.
    for token in &tokens {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '/');
        if let Some(date) = parse_iso_date(cleaned).or_else(|| parse_slash_date(cleaned)) {
            return Some(date);
        }
    }

    // Pass 2: 3-token month-name formats (DD Mon YYYY or Mon DD YYYY).
    for win in tokens.windows(3) {
        let a = win[0].trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let b = win[1].trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let c = win[2].trim_matches(|c: char| !c.is_ascii_alphanumeric());

        if let (Ok(day), Some(month), Ok(year)) = (a.parse::<u32>(), parse_month_name(b), c.parse::<i32>()) {
            if (1900..=2100).contains(&year) {
                if let Some(date) = NaiveDate::from_ymd_opt(year, month, day) {
                    return Some(date);
                }
            }
        }

        if let (Some(month), Ok(day), Ok(year)) = (parse_month_name(a), b.parse::<u32>(), c.parse::<i32>()) {
            if (1900..=2100).contains(&year) {
                if let Some(date) = NaiveDate::from_ymd_opt(year, month, day) {
                    return Some(date);
                }
            }
        }
    }

    None
}

/// Parses natural-language booking/date constraints relative to an explicit `today`.
pub fn parse_booking_query(query: &str, today: NaiveDate) -> ParsedBookingQuery {
    let lower = query.to_ascii_lowercase();
    let mut parsed = ParsedBookingQuery::default();

    // Booking type.
    if contains_word(&lower, "flight") || contains_word(&lower, "flights") || contains_word(&lower, "airline") {
        parsed.booking_type = Some("flight".to_string());
    } else if contains_word(&lower, "train") || contains_word(&lower, "trains") || contains_word(&lower, "rail") {
        parsed.booking_type = Some("train".to_string());
    } else if contains_word(&lower, "bus") || contains_word(&lower, "buses") {
        parsed.booking_type = Some("bus".to_string());
    } else if contains_word(&lower, "hotel") || contains_word(&lower, "stay") {
        parsed.booking_type = Some("hotel".to_string());
    } else if contains_word(&lower, "receipt") || contains_word(&lower, "invoice") {
        parsed.booking_type = Some("receipt".to_string());
    }

    // Relative dates.
    if let Some(exact) = parse_date_in_text(&lower) {
        parsed.exact_date = Some(exact);
    } else if contains_word(&lower, "tomorrow") {
        parsed.exact_date = Some(today + Duration::days(1));
    } else if contains_word(&lower, "today") {
        parsed.exact_date = Some(today);
    } else if lower.contains("next week") {
        let days_from_monday = i64::from(today.weekday().num_days_from_monday());
        let this_monday = today - Duration::days(days_from_monday);
        let next_monday = this_monday + Duration::days(7);
        let next_sunday = next_monday + Duration::days(6);
        parsed.date_range = Some((next_monday, next_sunday));
    } else if lower.contains("next month") {
        let (year, month) = if today.month() == 12 {
            (today.year() + 1, 1)
        } else {
            (today.year(), today.month() + 1)
        };
        parsed.year_month = Some((year, month));
    } else {
        // Look for explicit month name (+ optional 4-digit year).
        let tokens: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let explicit_year = tokens
            .iter()
            .filter_map(|t| {
                if t.len() == 4 {
                    t.parse::<i32>().ok().filter(|y| (1900..=2100).contains(y))
                } else {
                    None
                }
            })
            .next();

        for token in &tokens {
            if let Some(month) = parse_month_name(token) {
                let year = explicit_year.unwrap_or_else(|| {
                    if month >= today.month() {
                        today.year()
                    } else {
                        today.year() + 1
                    }
                });
                parsed.year_month = Some((year, month));
                break;
            }
        }
    }

    // Route parsing (origin/destination).
    let (origin, destination) = extract_route_from_query(query);
    parsed.origin = origin;
    parsed.destination = destination;

    // Fallback place terms for compact queries such as "delhi march".
    if parsed.origin.is_none() && parsed.destination.is_none() {
        for token in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
            if token.len() < 3 || is_query_stopword(token) || parse_month_name(token).is_some() {
                continue;
            }
            if token.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if !parsed.place_terms.contains(&token.to_string()) {
                parsed.place_terms.push(token.to_string());
            }
        }
    }

    parsed
}

/// Extracts booking fields from `text` and persists them unless the existing row is user-verified.
pub fn extract_and_save_booking(
    store: &Store,
    item_id: &str,
    text: &str,
) -> Result<Option<BookingFields>> {
    let Some(extracted) = extract_booking_fields(text) else {
        return Ok(None);
    };
    let patch = BookingFieldsPatch {
        booking_type: Some(extracted.booking_type),
        origin: extracted.origin,
        destination: extracted.destination,
        travel_date: extracted.travel_date,
        reference_code: extracted.reference_code,
        raw_confidence: Some(extracted.raw_confidence),
        ..Default::default()
    };
    let saved = store.upsert_booking_fields(item_id, &patch, false)?;
    Ok(Some(saved))
}

/// Runs structured-first search combining parsed booking constraints, hybrid search,
/// and closest-document fallback when no matches are found.
pub fn smart_search(
    store: &Store,
    query: &str,
    query_embedding: Option<&[f32]>,
    today: NaiveDate,
    options: &SearchOptions,
) -> Result<Vec<SmartSearchHit>> {
    if options.limit == 0 {
        return Ok(Vec::new());
    }

    let parsed = parse_booking_query(query, today);
    let has_structured_signal = parsed.booking_type.is_some()
        || parsed.origin.is_some()
        || parsed.destination.is_some()
        || parsed.exact_date.is_some()
        || parsed.year_month.is_some()
        || parsed.date_range.is_some()
        || !parsed.place_terms.is_empty();

    let mut results = Vec::new();
    let mut seen_items = HashSet::new();

    if has_structured_signal {
        let bookings = store.list_all_booking_fields()?;
        let mut matched_structured: Vec<(f64, BookingFields)> = Vec::new();
        for booking in bookings {
            if let Some(score) = score_booking_match(&booking, &parsed) {
                matched_structured.push((score, booking));
            }
        }
        matched_structured.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.1.item_id.cmp(&b.1.item_id))
        });

        for (score, booking) in matched_structured {
            if results.len() >= options.limit {
                break;
            }
            let Ok(item) = store.get_item(&booking.item_id) else {
                continue;
            };
            seen_items.insert(item.id.clone());
            let snippet = format_booking_snippet(&booking, &item.title);
            results.push(SmartSearchHit {
                item_id: item.id,
                title: item.title,
                category_id: item.category_id,
                score: 10.0 + score,
                source: SmartMatchSource::StructuredBooking,
                snippet,
                booking: Some(booking),
                is_fallback: false,
            });
        }
    }

    let hybrid_hits = hybrid_search(store, query, query_embedding, options)?;
    for hit in hybrid_hits {
        if results.len() >= options.limit {
            break;
        }
        if seen_items.insert(hit.item_id.clone()) {
            let booking = store.get_booking_fields(&hit.item_id)?;
            results.push(SmartSearchHit {
                item_id: hit.item_id,
                title: hit.title,
                category_id: hit.category_id,
                score: hit.score,
                source: SmartMatchSource::Hybrid,
                snippet: hit.snippet,
                booking,
                is_fallback: false,
            });
        }
    }

    if results.is_empty() {
        let fallback_limit = options.limit.min(5);
        for item in store.list_items(fallback_limit, 0)? {
            let booking = store.get_booking_fields(&item.id)?;
            let snippet = if item.body.trim().is_empty() {
                item.title.clone()
            } else {
                item.body.trim().to_string()
            };
            results.push(SmartSearchHit {
                item_id: item.id,
                title: item.title,
                category_id: item.category_id,
                score: 0.0,
                source: SmartMatchSource::Fallback,
                snippet,
                booking,
                is_fallback: true,
            });
        }
    }

    Ok(results)
}

fn score_booking_match(booking: &BookingFields, query: &ParsedBookingQuery) -> Option<f64> {
    let mut score = 0.0f64;
    let mut matched_any = false;

    if let Some(q_type) = &query.booking_type {
        if booking
            .booking_type
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case(q_type))
        {
            score += 2.0;
            matched_any = true;
        } else {
            return None;
        }
    }

    if let Some(q_origin) = &query.origin {
        if booking
            .origin
            .as_deref()
            .is_some_and(|b| place_matches(b, q_origin))
        {
            score += 2.0;
            matched_any = true;
        } else {
            return None;
        }
    }

    if let Some(q_dest) = &query.destination {
        if booking
            .destination
            .as_deref()
            .is_some_and(|b| place_matches(b, q_dest))
        {
            score += 2.0;
            matched_any = true;
        } else {
            return None;
        }
    }

    if let Some(q_date) = query.exact_date {
        let b_date = booking.travel_date.as_deref().and_then(parse_iso_date)?;
        if b_date == q_date {
            score += 3.0;
            matched_any = true;
        } else {
            return None;
        }
    }

    if let Some((q_year, q_month)) = query.year_month {
        let b_date = booking.travel_date.as_deref().and_then(parse_iso_date)?;
        if b_date.year() == q_year && b_date.month() == q_month {
            score += 2.5;
            matched_any = true;
        } else {
            return None;
        }
    }

    if let Some((start, end)) = query.date_range {
        let b_date = booking.travel_date.as_deref().and_then(parse_iso_date)?;
        if b_date >= start && b_date <= end {
            score += 2.5;
            matched_any = true;
        } else {
            return None;
        }
    }

    for term in &query.place_terms {
        let matches_origin = booking
            .origin
            .as_deref()
            .is_some_and(|o| place_matches(o, term));
        let matches_dest = booking
            .destination
            .as_deref()
            .is_some_and(|d| place_matches(d, term));
        let matches_loc = booking
            .location
            .as_deref()
            .is_some_and(|l| place_matches(l, term));
        if matches_origin || matches_dest || matches_loc {
            score += 2.0;
            matched_any = true;
        } else {
            return None;
        }
    }

    if matched_any {
        Some(score)
    } else {
        None
    }
}

fn place_matches(stored: &str, query: &str) -> bool {
    let s = stored.to_ascii_lowercase();
    let q = query.to_ascii_lowercase();
    s == q || s.contains(&q) || q.contains(&s)
}

fn format_booking_snippet(booking: &BookingFields, title: &str) -> String {
    let mut parts = Vec::new();
    if let Some(kind) = &booking.booking_type {
        parts.push(kind.clone());
    }
    match (&booking.origin, &booking.destination) {
        (Some(o), Some(d)) => parts.push(format!("{o} -> {d}")),
        (None, Some(d)) => parts.push(format!("to {d}")),
        (Some(o), None) => parts.push(format!("from {o}")),
        (None, None) => {}
    }
    if let Some(date) = &booking.travel_date {
        parts.push(date.clone());
    }
    if let Some(ref_code) = &booking.reference_code {
        parts.push(format!("Ref {ref_code}"));
    }
    if parts.is_empty() {
        title.to_string()
    } else {
        parts.join(" · ")
    }
}

fn detect_booking_type(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let has_flight = contains_word(&lower, "flight")
        || contains_word(&lower, "boarding")
        || contains_word(&lower, "airline");
    if has_flight {
        return Some("flight".to_string());
    }

    let has_train = contains_word(&lower, "train")
        || contains_word(&lower, "railway")
        || contains_word(&lower, "rail")
        || contains_word(&lower, "pnr");
    if has_train {
        return Some("train".to_string());
    }

    let has_bus = contains_word(&lower, "bus") && contains_word(&lower, "ticket");
    if has_bus || contains_word(&lower, "coach ticket") {
        return Some("bus".to_string());
    }

    let has_hotel = contains_word(&lower, "hotel")
        && (contains_word(&lower, "reservation")
            || contains_word(&lower, "booking")
            || contains_word(&lower, "check-in")
            || contains_word(&lower, "checkin"));
    if has_hotel {
        return Some("hotel".to_string());
    }

    let has_receipt = contains_word(&lower, "receipt")
        || contains_word(&lower, "invoice")
        || contains_word(&lower, "order confirmation")
        || (contains_word(&lower, "total") && contains_word(&lower, "paid"));
    if has_receipt {
        return Some("receipt".to_string());
    }

    None
}

fn extract_route(text: &str) -> (Option<String>, Option<String>) {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (idx, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        if lower == "from" && idx + 3 < tokens.len() && tokens[idx + 2].eq_ignore_ascii_case("to") {
            let origin = normalize_place(tokens[idx + 1]);
            let dest = normalize_place(tokens[idx + 3]);
            if !origin.is_empty() && !dest.is_empty() {
                return (Some(origin), Some(dest));
            }
        }
        if (*token == "->" || *token == "→" || lower == "to") && idx > 0 && idx + 1 < tokens.len() {
            let prev = tokens[idx - 1];
            let next = tokens[idx + 1];
            let origin = normalize_place(prev);
            let dest = normalize_place(next);
            if is_valid_place_token(&origin) && is_valid_place_token(&dest) {
                return (Some(origin), Some(dest));
            }
        }
    }
    (None, None)
}

fn extract_route_from_query(query: &str) -> (Option<String>, Option<String>) {
    let tokens: Vec<&str> = query.split_whitespace().collect();
    for (idx, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        if lower == "from" && idx + 3 < tokens.len() && tokens[idx + 2].eq_ignore_ascii_case("to") {
            let origin = normalize_place(tokens[idx + 1]);
            let dest = normalize_place(tokens[idx + 3]);
            if is_valid_place_token(&origin) && is_valid_place_token(&dest) {
                return (Some(origin), Some(dest));
            }
        }
    }

    for (idx, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        if (lower == "to" || *token == "->") && idx + 1 < tokens.len() {
            let dest = normalize_place(tokens[idx + 1]);
            if !is_valid_place_token(&dest) {
                continue;
            }
            let origin = if idx > 0 && lower != "to" {
                let cand = normalize_place(tokens[idx - 1]);
                if is_valid_place_token(&cand) {
                    Some(cand)
                } else {
                    None
                }
            } else if idx > 0 {
                let cand_raw = tokens[idx - 1].to_ascii_lowercase();
                if is_query_stopword(&cand_raw) {
                    None
                } else {
                    let cand = normalize_place(tokens[idx - 1]);
                    if is_valid_place_token(&cand) {
                        Some(cand)
                    } else {
                        None
                    }
                }
            } else {
                None
            };
            return (origin, Some(dest));
        }
    }

    (None, None)
}

fn is_valid_place_token(token: &str) -> bool {
    if token.len() < 3 {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    !is_query_stopword(&lower)
        && parse_month_name(&lower).is_none()
        && token.chars().all(|c| c.is_ascii_alphabetic())
}

fn normalize_place(raw: &str) -> String {
    let cleaned = raw.trim_matches(|c: char| !c.is_ascii_alphabetic());
    if cleaned.len() == 3 && cleaned.chars().all(|c| c.is_ascii_uppercase()) {
        return cleaned.to_string();
    }
    let mut chars = cleaned.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = first.to_ascii_uppercase().to_string();
    out.push_str(&chars.as_str().to_ascii_lowercase());
    out
}

fn extract_reference_code(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in ["pnr:", "pnr ", "booking ref:", "confirmation #", "confirmation:", "ref:"] {
        if let Some(pos) = lower.find(marker) {
            let after = &text[pos + marker.len()..];
            let token = after
                .split_whitespace()
                .next()
                .map(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric()));
            if let Some(code) = token {
                if code.len() >= 4 && code.chars().any(|c| c.is_ascii_digit() || c.is_ascii_uppercase()) {
                    return Some(code.to_ascii_uppercase());
                }
            }
        }
    }
    None
}

fn parse_iso_date(token: &str) -> Option<NaiveDate> {
    let parts: Vec<&str> = token.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year = parts[0].parse::<i32>().ok()?;
    let month = parts[1].parse::<u32>().ok()?;
    let day = parts[2].parse::<u32>().ok()?;
    NaiveDate::from_ymd_opt(year, month, day)
}

fn parse_slash_date(token: &str) -> Option<NaiveDate> {
    let parts: Vec<&str> = token.split('/').collect();
    if parts.len() != 3 {
        return None;
    }
    let day = parts[0].parse::<u32>().ok()?;
    let month = parts[1].parse::<u32>().ok()?;
    let year = parts[2].parse::<i32>().ok()?;
    if !(1900..=2100).contains(&year) {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day)
}

fn parse_month_name(token: &str) -> Option<u32> {
    match token.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn contains_word(haystack_lower: &str, word: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|t| t == word)
}

fn is_query_stopword(token: &str) -> bool {
    matches!(
        token,
        "flight"
            | "flights"
            | "train"
            | "trains"
            | "bus"
            | "buses"
            | "hotel"
            | "receipt"
            | "invoice"
            | "ticket"
            | "tickets"
            | "booking"
            | "from"
            | "to"
            | "in"
            | "on"
            | "for"
            | "the"
            | "next"
            | "week"
            | "month"
            | "today"
            | "tomorrow"
            | "my"
            | "at"
    )
}
