use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::error::SecondBrainError;
use secondbrain_core::store::{NewItem, Store, UpdateItem};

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
            "secondbrain-store-{label}-{}-{unique}",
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

fn sample_item(title: &str) -> NewItem {
    NewItem {
        title: title.to_string(),
        body: "sample body".to_string(),
        source_url: None,
        kind: "note".to_string(),
        category_id: None,
        category_confidence: None,
    }
}

#[test]
fn store_opens_with_wal_and_foreign_keys() {
    let tmp = TempDir::new("wal");
    let paths = tmp.app_paths();
    let store = Store::open(&paths).unwrap();

    assert_eq!(store.journal_mode().unwrap(), "wal");
    assert!(store.foreign_keys_enabled().unwrap());
    assert_eq!(store.schema_version().unwrap(), 3);

    let conn = Connection::open(paths.database_path()).unwrap();
    let expected_tables = [
        "schema_migrations",
        "categories",
        "items",
        "booking_fields",
        "attachments",
        "reminders",
        "chunks",
        "embeddings",
        "classification_preferences",
    ];
    for table in expected_tables {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "expected table {table} to exist");
    }
}

#[test]
fn store_migrations_are_idempotent() {
    let tmp = TempDir::new("idempotent");
    let paths = tmp.app_paths();

    {
        let store = Store::open(&paths).unwrap();
        assert_eq!(store.schema_version().unwrap(), 3);
    }

    let store = Store::open(&paths).unwrap();
    assert_eq!(store.schema_version().unwrap(), 3);

    let conn = Connection::open(paths.database_path()).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 3);
}

#[test]
fn store_item_crud_round_trip() {
    let tmp = TempDir::new("crud");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let first = store.create_item(sample_item("First")).unwrap();
    let second = store.create_item(sample_item("Second")).unwrap();

    let fetched = store.get_item(&first.id).unwrap();
    assert_eq!(fetched, first);

    let page1 = store.list_items(1, 0).unwrap();
    let page2 = store.list_items(1, 1).unwrap();
    assert_eq!(page1.len(), 1);
    assert_eq!(page2.len(), 1);
    assert_eq!(page1[0].id, second.id);
    assert_eq!(page2[0].id, first.id);

    let updated = store
        .update_item(
            &first.id,
            UpdateItem {
                title: Some("First Updated".to_string()),
                body: Some("Updated body".to_string()),
                source_url: Some(Some("https://example.com".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "First Updated");
    assert_eq!(updated.body, "Updated body");
    assert_eq!(updated.source_url.as_deref(), Some("https://example.com"));
    assert!(chrono::DateTime::parse_from_rfc3339(&updated.updated_at).is_ok());

    store.delete_item(&first.id).unwrap();
    let err = store.get_item(&first.id).unwrap_err();
    assert!(matches!(err, SecondBrainError::NotFound(_)));
}

#[test]
fn store_foreign_keys_enforced() {
    let tmp = TempDir::new("fk");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let mut bad_item = sample_item("Bad Category");
    bad_item.category_id = Some("non-existent-category".to_string());
    let err = store.create_item(bad_item).unwrap_err();
    assert!(matches!(err, SecondBrainError::Database(_)));

    let src = tmp.path.join("note.txt");
    fs::write(&src, b"hello").unwrap();
    let err = store
        .attach_file_copy("non-existent-item", &src, "text/plain")
        .unwrap_err();
    assert!(matches!(
        err,
        SecondBrainError::NotFound(_) | SecondBrainError::Database(_)
    ));
}

#[test]
fn store_attach_file_copy_leaves_original_and_deduplicates() {
    let tmp = TempDir::new("attach-dedup");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_a = store.create_item(sample_item("Item A")).unwrap();
    let item_b = store.create_item(sample_item("Item B")).unwrap();

    let payload = b"content-addressed payload bytes";
    let src_a = tmp.path.join("receipt-a.txt");
    let src_b = tmp.path.join("receipt-b.txt");
    fs::write(&src_a, payload).unwrap();
    fs::write(&src_b, payload).unwrap();

    let att_a = store
        .attach_file_copy(&item_a.id, &src_a, "text/plain")
        .unwrap();
    assert!(src_a.exists());
    assert_eq!(fs::read(&src_a).unwrap(), payload);

    let blob_path = store.get_blob_path(&att_a.sha256).unwrap();
    let expected_suffix = PathBuf::from(&att_a.sha256[0..2]).join(&att_a.sha256);
    assert!(blob_path.ends_with(&expected_suffix));
    assert_eq!(fs::read(&blob_path).unwrap(), payload);
    assert_eq!(att_a.size_bytes, payload.len() as u64);

    let att_b = store
        .attach_file_copy(&item_b.id, &src_b, "text/plain")
        .unwrap();
    assert_eq!(att_a.sha256, att_b.sha256);
    assert_ne!(att_a.id, att_b.id);

    let shard_dir = blob_path.parent().unwrap();
    let entries: Vec<_> = fs::read_dir(shard_dir).unwrap().collect();
    assert_eq!(entries.len(), 1);
}

#[test]
fn store_delete_item_cascades_db_rows_but_keeps_blob() {
    let tmp = TempDir::new("cascade-keep-blob");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item = store.create_item(sample_item("Owner")).unwrap();

    let src = tmp.path.join("doc.txt");
    fs::write(&src, b"keep this blob").unwrap();
    let att = store
        .attach_file_copy(&item.id, &src, "text/plain")
        .unwrap();
    let blob_path = store.get_blob_path(&att.sha256).unwrap();
    assert!(blob_path.exists());

    store.delete_item(&item.id).unwrap();
    assert!(store.list_attachments_for_item(&item.id).unwrap().is_empty());
    assert!(blob_path.exists());
}

#[test]
fn store_blob_path_rejects_traversal_and_invalid_hashes() {
    let tmp = TempDir::new("invalid-hash");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let bad_inputs = [
        "",
        "../secret",
        "../../etc/passwd",
        "/etc/passwd",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\\",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "abcdef",
        "gggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggg",
    ];
    for input in bad_inputs {
        let err = store.get_blob_path(input).unwrap_err();
        assert!(
            matches!(err, SecondBrainError::InvalidPath(_)),
            "expected InvalidPath for {input:?}, got {err:?}"
        );
    }
}

#[test]
fn store_remove_unreferenced_blob_respects_confirm_and_refs() {
    let tmp = TempDir::new("remove-blob");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item = store.create_item(sample_item("Owner")).unwrap();

    let src = tmp.path.join("blob.txt");
    fs::write(&src, b"blob lifecycle").unwrap();
    let att = store
        .attach_file_copy(&item.id, &src, "text/plain")
        .unwrap();
    let blob_path = store.get_blob_path(&att.sha256).unwrap();
    assert!(blob_path.exists());

    // Without confirmation, keep blob.
    assert!(!store.remove_unreferenced_blob(&att.sha256, false).unwrap());
    assert!(blob_path.exists());

    // With confirmation while still referenced, keep blob.
    assert!(!store.remove_unreferenced_blob(&att.sha256, true).unwrap());
    assert!(blob_path.exists());

    // Delete referencing DB row; blob still exists until explicit cleanup.
    let deleted = store.delete_attachment_record(&att.id, true).unwrap();
    assert_eq!(deleted.id, att.id);
    assert!(blob_path.exists());

    // Now explicit cleanup with confirmation removes the blob.
    assert!(store.remove_unreferenced_blob(&att.sha256, true).unwrap());
    assert!(!blob_path.exists());
}

#[test]
fn store_attach_missing_file_fails_cleanly() {
    let tmp = TempDir::new("missing-file");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item = store.create_item(sample_item("Owner")).unwrap();

    let missing = tmp.path.join("does-not-exist.pdf");
    let err = store
        .attach_file_copy(&item.id, &missing, "application/pdf")
        .unwrap_err();
    assert!(matches!(err, SecondBrainError::Io(_)));
    assert!(store.list_attachments_for_item(&item.id).unwrap().is_empty());
}
