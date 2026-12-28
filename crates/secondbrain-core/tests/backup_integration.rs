use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::bookings::extract_and_save_booking;
use secondbrain_core::config::CategorySpec;
use secondbrain_core::error::SecondBrainError;
use secondbrain_core::extract::ingest_attachment;
use secondbrain_core::search::keyword_search;
use secondbrain_core::store::{NewItem, Store};
use secondbrain_core::transfer::{export_backup, import_backup, EXPORT_MANIFEST_FILENAME};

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
            "secondbrain-backup-{label}-{}-{unique}",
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

fn populate_sample_store(tmp: &TempDir, store: &Store) -> (String, String, Vec<u8>) {
    let cats = store
        .sync_categories(&[CategorySpec {
            name: "Travel".to_string(),
            description: "Trips and bookings".to_string(),
            examples: vec!["Flight ticket".to_string()],
            color: Some("#10B981".to_string()),
        }])
        .unwrap();
    let cat_id = cats[0].id.clone();

    let item = store
        .create_item(NewItem {
            title: "Delhi Trip".to_string(),
            body: "train ticket delhi january itinerary".to_string(),
            source_url: Some("https://travel.example/trip".to_string()),
            kind: "document".to_string(),
            category_id: Some(cat_id.clone()),
            category_confidence: Some(0.95),
        })
        .unwrap();

    store.correct_item_category(&item.id, &cat_id).unwrap();
    extract_and_save_booking(
        store,
        &item.id,
        "Train ticket from Mumbai to Delhi on 2027-01-18 PNR: ZX9999",
    )
    .unwrap();

    let payload = b"unique attachment searchable content alphaomega".to_vec();
    let src_file = tmp.path.join("itinerary.txt");
    fs::write(&src_file, &payload).unwrap();
    let ingested = ingest_attachment(store, &item.id, &src_file).unwrap();

    let chunks = store.list_chunks_for_attachment(&ingested.attachment.id).unwrap();
    store
        .upsert_chunk_embedding(&chunks[0].id, "embed-v1", &[0.5, 0.25, 0.75])
        .unwrap();

    store
        .create_reminder(&item.id, "2027-01-17T09:00:00Z")
        .unwrap();

    (item.id, ingested.attachment.sha256, payload)
}

#[test]
fn export_import_full_round_trip() {
    let tmp = TempDir::new("roundtrip");
    let src_store = Store::open(&tmp.app_paths("src")).unwrap();
    let (item_id, sha256, payload) = populate_sample_store(&tmp, &src_store);

    let backup_dir = tmp.path.join("backup");
    let exp = export_backup(&src_store, &backup_dir).unwrap();
    assert_eq!(exp.categories, 1);
    assert_eq!(exp.items, 1);
    assert_eq!(exp.booking_fields, 1);
    assert_eq!(exp.attachments, 1);
    assert_eq!(exp.blobs_copied, 1);
    assert_eq!(exp.reminders, 1);
    assert_eq!(exp.chunks, 1);
    assert_eq!(exp.embeddings, 1);
    assert_eq!(exp.classification_preferences, 1);

    let mut dst_store = Store::open(&tmp.app_paths("dst")).unwrap();
    let imp = import_backup(&mut dst_store, &backup_dir).unwrap();
    assert_eq!(imp.categories, 1);
    assert_eq!(imp.items, 1);
    assert_eq!(imp.booking_fields, 1);
    assert_eq!(imp.attachments, 1);
    assert_eq!(imp.blobs_copied, 1);
    assert_eq!(imp.reminders, 1);
    assert_eq!(imp.chunks, 1);
    assert_eq!(imp.embeddings, 1);
    assert_eq!(imp.classification_preferences, 1);

    let dst_item = dst_store.get_item(&item_id).unwrap();
    assert_eq!(dst_item.title, "Delhi Trip");
    assert_eq!(
        dst_store.get_booking_fields(&item_id).unwrap().unwrap().destination.as_deref(),
        Some("Delhi")
    );
    assert_eq!(dst_store.list_reminders_for_item(&item_id).unwrap().len(), 1);
    assert_eq!(dst_store.list_classification_preferences().unwrap().len(), 1);
    assert_eq!(dst_store.list_embeddings_with_chunks(None).unwrap().len(), 1);

    let dst_blob = dst_store.get_blob_path(&sha256).unwrap();
    assert_eq!(fs::read(dst_blob).unwrap(), payload);
}

#[test]
fn fts_search_works_immediately_after_import() {
    let tmp = TempDir::new("fts-after-import");
    let src_store = Store::open(&tmp.app_paths("src")).unwrap();
    let (item_id, _, _) = populate_sample_store(&tmp, &src_store);

    let backup_dir = tmp.path.join("backup");
    export_backup(&src_store, &backup_dir).unwrap();

    let mut dst_store = Store::open(&tmp.app_paths("dst")).unwrap();
    import_backup(&mut dst_store, &backup_dir).unwrap();

    let body_hits = keyword_search(&dst_store, "train ticket delhi january", 10).unwrap();
    assert_eq!(body_hits.len(), 1);
    assert_eq!(body_hits[0].0, item_id);

    let chunk_hits = keyword_search(&dst_store, "alphaomega", 10).unwrap();
    assert_eq!(chunk_hits.len(), 1);
    assert_eq!(chunk_hits[0].0, item_id);
}

#[test]
fn import_rejects_tampered_blob_without_mutating_db() {
    let tmp = TempDir::new("tampered");
    let src_store = Store::open(&tmp.app_paths("src")).unwrap();
    let (_, sha256, _) = populate_sample_store(&tmp, &src_store);

    let backup_dir = tmp.path.join("backup");
    export_backup(&src_store, &backup_dir).unwrap();

    let blob_path = backup_dir.join("attachments").join(&sha256[0..2]).join(&sha256);
    let mut bytes = fs::read(&blob_path).unwrap();
    bytes[0] ^= 0xFF;
    fs::write(&blob_path, bytes).unwrap();

    let mut dst_store = Store::open(&tmp.app_paths("dst")).unwrap();
    let err = import_backup(&mut dst_store, &backup_dir).unwrap_err();
    assert!(matches!(err, SecondBrainError::Config(_)));
    assert!(dst_store.list_items(10, 0).unwrap().is_empty());
    assert!(dst_store.list_categories().unwrap().is_empty());
}

#[test]
fn import_same_backup_twice_is_idempotent() {
    let tmp = TempDir::new("idempotent");
    let src_store = Store::open(&tmp.app_paths("src")).unwrap();
    populate_sample_store(&tmp, &src_store);

    let backup_dir = tmp.path.join("backup");
    export_backup(&src_store, &backup_dir).unwrap();

    let mut dst_store = Store::open(&tmp.app_paths("dst")).unwrap();
    let first = import_backup(&mut dst_store, &backup_dir).unwrap();
    let second = import_backup(&mut dst_store, &backup_dir).unwrap();
    assert_eq!(first.blobs_copied, 1);
    assert_eq!(second.blobs_copied, 0);
    assert_eq!(dst_store.list_items(10, 0).unwrap().len(), 1);
    assert_eq!(dst_store.list_categories().unwrap().len(), 1);
    assert_eq!(dst_store.list_classification_preferences().unwrap().len(), 1);
}

#[test]
fn delete_attachment_record_enforces_confirm_and_preserves_blob() {
    let tmp = TempDir::new("delete-guard");
    let store = Store::open(&tmp.app_paths("data")).unwrap();
    let item = store
        .create_item(NewItem {
            title: "Owner".to_string(),
            body: String::new(),
            source_url: None,
            kind: "document".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap();

    let src = tmp.path.join("keep.txt");
    fs::write(&src, b"preserve me").unwrap();
    let att = store.attach_file_copy(&item.id, &src, "text/plain").unwrap();
    let blob_path = store.get_blob_path(&att.sha256).unwrap();

    assert!(store.delete_attachment_record(&att.id, false).is_err());
    assert_eq!(store.list_attachments_for_item(&item.id).unwrap().len(), 1);
    assert!(blob_path.exists());

    let deleted = store.delete_attachment_record(&att.id, true).unwrap();
    assert_eq!(deleted.id, att.id);
    assert!(store.list_attachments_for_item(&item.id).unwrap().is_empty());
    assert!(blob_path.exists());
}

#[test]
fn import_rejects_missing_manifest_and_bad_version() {
    let tmp = TempDir::new("bad-manifest");
    let mut dst_store = Store::open(&tmp.app_paths("dst")).unwrap();

    let empty_dir = tmp.path.join("empty");
    fs::create_dir_all(&empty_dir).unwrap();
    assert!(import_backup(&mut dst_store, &empty_dir).is_err());

    let bad_dir = tmp.path.join("bad-ver");
    fs::create_dir_all(&bad_dir).unwrap();
    let manifest = serde_json::json!({
        "format_version": 999,
        "app_version": "0.0.1",
        "schema_version": 3,
        "exported_at": "2026-12-28T00:00:00Z",
        "categories": [],
        "items": [],
        "booking_fields": [],
        "attachments": [],
        "reminders": [],
        "chunks": [],
        "embeddings": [],
        "classification_preferences": []
    });
    fs::write(bad_dir.join(EXPORT_MANIFEST_FILENAME), manifest.to_string()).unwrap();
    assert!(matches!(
        import_backup(&mut dst_store, &bad_dir).unwrap_err(),
        SecondBrainError::Config(_)
    ));
}
