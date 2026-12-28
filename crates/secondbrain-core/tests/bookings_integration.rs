use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::bookings::{
    extract_and_save_booking, extract_booking_fields, smart_search, SmartMatchSource,
};
use secondbrain_core::search::SearchOptions;
use secondbrain_core::store::{BookingFieldsPatch, NewItem, Store};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "secondbrain-bookings-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn app_paths(&self) -> AppPaths {
        AppPaths::new(self.path.join("data")).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn create_item(store: &Store, title: &str, body: &str) -> String {
    store
        .create_item(NewItem {
            title: title.to_string(),
            body: body.to_string(),
            source_url: None,
            kind: "document".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap()
        .id
}

#[test]
fn extract_train_ticket_fields() {
    let text = "Train ticket confirmed. From Mumbai to Delhi on 2027-01-18. PNR: AB12345.";
    let extracted = extract_booking_fields(text).expect("expected train booking");
    assert_eq!(extracted.booking_type, "train");
    assert_eq!(extracted.origin.as_deref(), Some("Mumbai"));
    assert_eq!(extracted.destination.as_deref(), Some("Delhi"));
    assert_eq!(extracted.travel_date.as_deref(), Some("2027-01-18"));
    assert_eq!(extracted.reference_code.as_deref(), Some("AB12345"));
    assert!(extracted.raw_confidence > 0.5);
}

#[test]
fn extract_flight_ticket_fields() {
    let text = "Flight boarding pass: DEL to BLR on 14 Mar 2027. Booking Ref: FL9876.";
    let extracted = extract_booking_fields(text).expect("expected flight booking");
    assert_eq!(extracted.booking_type, "flight");
    assert_eq!(extracted.origin.as_deref(), Some("DEL"));
    assert_eq!(extracted.destination.as_deref(), Some("BLR"));
    assert_eq!(extracted.travel_date.as_deref(), Some("2027-03-14"));
    assert_eq!(extracted.reference_code.as_deref(), Some("FL9876"));
}

#[test]
fn extract_receipt_and_no_false_positive_on_ordinary_note() {
    let receipt = extract_booking_fields("Store receipt #1024. Total paid 42.50 on 2026-12-20.");
    assert_eq!(receipt.unwrap().booking_type, "receipt");

    let note = extract_booking_fields("Met Alex for coffee and discussed Rust lifetimes.");
    assert!(note.is_none());
}

#[test]
fn smart_search_delhi_march_prioritizes_structured_booking() {
    let tmp = TempDir::new("delhi-march");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let booking_item = create_item(&store, "Upload 42", "scan attachment");
    extract_and_save_booking(
        &store,
        &booking_item,
        "Train ticket from Mumbai to Delhi on 14 Mar 2027 PNR: TR9999",
    )
    .unwrap();

    let _unrelated_note = create_item(
        &store,
        "Delhi March reading list",
        "Some general notes mentioning delhi and march events.",
    );

    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
    let hits = smart_search(&store, "delhi march", None, today, &SearchOptions::default()).unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].item_id, booking_item);
    assert_eq!(hits[0].source, SmartMatchSource::StructuredBooking);
    assert!(!hits[0].is_fallback);
}

#[test]
fn smart_search_relative_next_month_and_tomorrow() {
    let tmp = TempDir::new("relative-dates");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();

    let flight_jan = create_item(&store, "Jan Flight", "itinerary");
    extract_and_save_booking(
        &store,
        &flight_jan,
        "Flight from Bengaluru to Delhi on 2027-01-12",
    )
    .unwrap();

    let bus_tomorrow = create_item(&store, "Tomorrow Trip", "ticket");
    extract_and_save_booking(
        &store,
        &bus_tomorrow,
        "Flight from Mumbai to Bengaluru on 2026-12-29",
    )
    .unwrap();

    let next_month_hits = smart_search(
        &store,
        "flight to delhi next month",
        None,
        today,
        &SearchOptions::default(),
    )
    .unwrap();
    assert_eq!(next_month_hits[0].item_id, flight_jan);
    assert_eq!(next_month_hits[0].source, SmartMatchSource::StructuredBooking);

    let tomorrow_hits = smart_search(
        &store,
        "mumbai to bengaluru tomorrow",
        None,
        today,
        &SearchOptions::default(),
    )
    .unwrap();
    assert_eq!(tomorrow_hits[0].item_id, bus_tomorrow);
    assert_eq!(tomorrow_hits[0].source, SmartMatchSource::StructuredBooking);
}

#[test]
fn user_verified_booking_fields_survive_reextraction() {
    let tmp = TempDir::new("verified-lock");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Ticket", "booking");

    extract_and_save_booking(
        &store,
        &item_id,
        "Train ticket from Pune to Delhi on 2027-01-18",
    )
    .unwrap();

    let corrected = store
        .update_booking_fields(
            &item_id,
            &BookingFieldsPatch {
                destination: Some("Jaipur".to_string()),
                travel_date: Some("2027-02-02".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(corrected.user_verified);
    assert_eq!(corrected.destination.as_deref(), Some("Jaipur"));

    // Re-running automatic extraction must NOT overwrite user-verified values.
    let after = extract_and_save_booking(
        &store,
        &item_id,
        "Train ticket from Pune to Chennai on 2027-05-05",
    )
    .unwrap()
    .unwrap();
    assert!(after.user_verified);
    assert_eq!(after.destination.as_deref(), Some("Jaipur"));
    assert_eq!(after.travel_date.as_deref(), Some("2027-02-02"));
}

#[test]
fn smart_search_returns_fallback_when_no_exact_match() {
    let tmp = TempDir::new("fallback");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Recent Note", "everyday memo");
    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();

    let hits = smart_search(
        &store,
        "zzzxxyyunknownquery",
        None,
        today,
        &SearchOptions::default(),
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item_id, item_id);
    assert!(hits[0].is_fallback);
    assert_eq!(hits[0].source, SmartMatchSource::Fallback);
}
