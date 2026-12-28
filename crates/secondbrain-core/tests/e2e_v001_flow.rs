use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::bookings::{extract_and_save_booking, smart_search, SmartMatchSource};
use secondbrain_core::config::{
    ensure_default_categories_file, load_categories_file, AppSettings,
};
use secondbrain_core::extract::{ingest_attachment, ExtractionStatus};
use secondbrain_core::model::{ClassificationOutcome, ModelClient};
use secondbrain_core::reminders::default_due_soon_window;
use secondbrain_core::search::{hybrid_search, keyword_search, MatchReason, SearchOptions};
use secondbrain_core::store::{NewItem, Store, UpdateItem};
use secondbrain_core::transfer::{export_backup, import_backup};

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
            "secondbrain-e2e-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn app_paths(&self, subdir: &str) -> AppPaths {
        AppPaths::new(self.path.join(subdir)).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn spawn_classify_mock(response_json: String) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 16 * 1024];
        let _ = stream.read(&mut buf);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_json}",
            response_json.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });
    (format!("http://{addr}"), handle)
}

fn write_test_pdf(path: &Path, text: &str) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! {
            "F1" => font_id,
        },
    });
    let content = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 18.into()]),
            Operation::new("Td", vec![40.into(), 700.into()]),
            Operation::new("Tj", vec![Object::string_literal(text)]),
            Operation::new("ET", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.compress();
    doc.save(path).unwrap();
}

#[test]
fn full_v001_end_to_end_flow() {
    let tmp = TempDir::new("v001");

    // 1. Bootstrap clean store and default categories.
    let src_paths = tmp.app_paths("src");
    let store = Store::open(&src_paths).unwrap();
    assert_eq!(store.journal_mode().unwrap(), "wal");
    assert!(store.foreign_keys_enabled().unwrap());
    assert_eq!(store.schema_version().unwrap(), 3);

    let cat_path = ensure_default_categories_file(&src_paths).unwrap();
    let specs = load_categories_file(&cat_path).unwrap();
    let categories = store.sync_categories(&specs).unwrap();
    assert!(categories.len() >= 4);

    let notes_cat = categories
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("Notes"))
        .unwrap()
        .clone();
    let reading_cat = categories
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("Reading"))
        .unwrap()
        .clone();

    // 2. Capture a thought.
    let note = store
        .create_item(NewItem {
            title: "Architecture essay to read".to_string(),
            body: "Interesting local-first storage writeup.".to_string(),
            source_url: Some("https://engineering.example/local-first".to_string()),
            kind: "link".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap();

    // 3. Classify via local mock server and apply a user correction.
    let (mock_url, handle) = spawn_classify_mock(
        r#"{"choices":[{"message":{"content":"{\"category\":\"Notes\",\"confidence\":0.72,\"rationale\":\"general text\"}"}}]}"#
            .to_string(),
    );
    let client = ModelClient::new(&AppSettings {
        base_url: mock_url,
        chat_model: Some("local-chat".to_string()),
        embedding_model: None,
        api_key: None,
        timeout_ms: 3_000,
    })
    .unwrap();
    let classified = client
        .classify_item(&format!("{} {}", note.title, note.body), &categories, &[])
        .unwrap();
    handle.join().unwrap();
    match classified {
        ClassificationOutcome::Classified(res) => {
            assert_eq!(res.category_id, notes_cat.id);
            store
                .update_item(
                    &note.id,
                    UpdateItem {
                        category_id: Some(Some(res.category_id)),
                        category_confidence: Some(Some(res.confidence)),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        ClassificationOutcome::Unavailable { reason } => panic!("unexpected offline: {reason}"),
    }

    let (corrected_note, pref) = store
        .correct_item_category(&note.id, &reading_cat.id)
        .unwrap();
    assert_eq!(corrected_note.category_confidence, Some(1.0));
    assert_eq!(corrected_note.category_id.as_deref(), Some(reading_cat.id.as_str()));
    assert_eq!(pref.weight, 1.0);
    assert_eq!(store.list_classification_preferences().unwrap().len(), 1);

    // 4. Ingest randomly-named PDF ticket & extract structured booking fields.
    let ticket_item = store
        .create_item(NewItem {
            title: "Uploaded scan".to_string(),
            body: String::new(),
            source_url: None,
            kind: "document".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap();

    let pdf_path = tmp.path.join("scan_847291.pdf");
    let pdf_text = "Train Ticket from Mumbai to Delhi on 2027-01-15 PNR: E2E1234";
    write_test_pdf(&pdf_path, pdf_text);
    let orig_pdf_bytes = fs::read(&pdf_path).unwrap();

    let ingested = ingest_attachment(&store, &ticket_item.id, &pdf_path).unwrap();
    assert!(pdf_path.exists());
    assert_eq!(fs::read(&pdf_path).unwrap(), orig_pdf_bytes);
    assert!(matches!(ingested.extraction, ExtractionStatus::Extracted { .. }));
    assert!(ingested.chunk_count >= 1);

    let extracted_text = ingested.attachment.extracted_text.clone().unwrap();
    let booking = extract_and_save_booking(&store, &ticket_item.id, &extracted_text)
        .unwrap()
        .expect("expected extracted booking fields");
    assert_eq!(booking.booking_type.as_deref(), Some("train"));
    assert_eq!(booking.origin.as_deref(), Some("Mumbai"));
    assert_eq!(booking.destination.as_deref(), Some("Delhi"));
    assert_eq!(booking.travel_date.as_deref(), Some("2027-01-15"));

    // 5. Find ticket by description (keyword + structured relative-date smart search).
    let kw_hits = keyword_search(&store, "train ticket delhi", 10).unwrap();
    assert_eq!(kw_hits.len(), 1);
    assert_eq!(kw_hits[0].0, ticket_item.id);

    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
    let smart_hits = smart_search(
        &store,
        "delhi next month",
        None,
        today,
        &SearchOptions::default(),
    )
    .unwrap();
    assert!(!smart_hits.is_empty());
    assert_eq!(smart_hits[0].item_id, ticket_item.id);
    assert_eq!(smart_hits[0].source, SmartMatchSource::StructuredBooking);
    assert!(!smart_hits[0].is_fallback);

    // 6. Semantic & Hybrid RRF search.
    let ticket_chunks = store.list_chunks_for_item(&ticket_item.id).unwrap();
    store
        .upsert_chunk_embedding(&ticket_chunks[0].id, "e2e-embed", &[1.0, 0.0, 0.0])
        .unwrap();
    let hybrid_hits = hybrid_search(
        &store,
        "train ticket delhi",
        Some(&[1.0, 0.0, 0.0]),
        &SearchOptions::default(),
    )
    .unwrap();
    assert!(!hybrid_hits.is_empty());
    assert_eq!(hybrid_hits[0].item_id, ticket_item.id);
    assert_eq!(hybrid_hits[0].match_reason, MatchReason::Hybrid);
    assert!(hybrid_hits[0].keyword_rank.is_some());
    assert!(hybrid_hits[0].semantic_rank.is_some());

    // 7. Reminder lifecycle: create -> due soon -> fire -> mark fired -> snooze -> refire.
    let due_dt: DateTime<Utc> = DateTime::parse_from_rfc3339("2026-12-29T10:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let now_before = DateTime::parse_from_rfc3339("2026-12-28T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);

    let rem = store
        .create_reminder(&ticket_item.id, "2026-12-29T10:00:00Z")
        .unwrap();
    assert_eq!(
        store
            .list_due_soon(now_before, default_due_soon_window())
            .unwrap()
            .len(),
        1
    );
    assert!(store.list_due_to_fire(now_before).unwrap().is_empty());

    let to_fire = store.list_due_to_fire(due_dt).unwrap();
    assert_eq!(to_fire.len(), 1);
    assert_eq!(to_fire[0].reminder_id, rem.id);
    assert_eq!(to_fire[0].item_title, "Uploaded scan");

    store.mark_reminder_fired(&rem.id, due_dt).unwrap();
    assert!(store.list_due_to_fire(due_dt).unwrap().is_empty());

    let snoozed = store
        .snooze_reminder(&rem.id, due_dt, Duration::hours(2))
        .unwrap();
    assert!(snoozed.fired_at.is_none());
    assert_eq!(
        store.list_due_to_fire(due_dt + Duration::hours(2)).unwrap().len(),
        1
    );

    // 8. Export & import round-trip into a brand-new empty store.
    let backup_dir = tmp.path.join("backup");
    let exp = export_backup(&store, &backup_dir).unwrap();
    assert_eq!(exp.items, 2);
    assert_eq!(exp.attachments, 1);
    assert_eq!(exp.blobs_copied, 1);
    assert_eq!(exp.booking_fields, 1);
    assert_eq!(exp.reminders, 1);

    let mut restored = Store::open(&tmp.app_paths("restored")).unwrap();
    let imp = import_backup(&mut restored, &backup_dir).unwrap();
    assert_eq!(imp.items, 2);
    assert_eq!(imp.attachments, 1);
    assert_eq!(imp.blobs_copied, 1);

    let restored_blob = restored.get_blob_path(&ingested.attachment.sha256).unwrap();
    assert_eq!(fs::read(restored_blob).unwrap(), orig_pdf_bytes);
    assert_eq!(
        restored
            .get_booking_fields(&ticket_item.id)
            .unwrap()
            .unwrap()
            .destination
            .as_deref(),
        Some("Delhi")
    );
    assert_eq!(restored.list_reminders_for_item(&ticket_item.id).unwrap().len(), 1);
    assert_eq!(
        keyword_search(&restored, "train ticket delhi", 10).unwrap()[0].0,
        ticket_item.id
    );
    assert_eq!(
        smart_search(
            &restored,
            "delhi next month",
            None,
            today,
            &SearchOptions::default(),
        )
        .unwrap()[0]
            .item_id,
        ticket_item.id
    );
}
