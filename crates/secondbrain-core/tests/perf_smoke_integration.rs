use std::fs;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use rusqlite::{params, Connection};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::bookings::smart_search;
use secondbrain_core::search::{hybrid_search, keyword_search, SearchOptions};
use secondbrain_core::store::{encode_f32_le, Store};

const ITEM_COUNT: usize = 1_000;
const EMBEDDING_DIM: usize = 64;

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
            "secondbrain-perf-smoke-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn synthetic_vector(seed: usize) -> Vec<f32> {
    (0..EMBEDDING_DIM)
        .map(|d| (((seed * 29 + d * 13) % 97) as f32) / 96.0)
        .collect()
}

#[test]
fn perf_smoke_1000_items_search_and_cold_start() {
    let tmp = TempDir::new("1k");
    let data_dir = tmp.path.join("data");
    let paths = AppPaths::new(data_dir.clone()).unwrap();

    // Create schema via Store::open, then seed 1,000 items in a single transaction.
    let store = Store::open(&paths).unwrap();
    drop(store);

    let mut conn = Connection::open(paths.database_path()).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")
        .unwrap();
    let tx = conn.transaction().unwrap();
    let ts = "2026-12-28T12:00:00Z";
    for i in 0..ITEM_COUNT {
        let item_id = format!("item-{i:04}");
        let chunk_id = format!("chunk-{i:04}");
        let emb_id = format!("emb-{i:04}");
        let is_target = i % 25 == 0;
        let title = if is_target {
            format!("Delhi train ticket #{i}")
        } else {
            format!("Smoke note #{i}")
        };
        let body = if is_target {
            "train ticket delhi january confirmed".to_string()
        } else {
            format!("ordinary note body entry {i}")
        };
        tx.execute(
            "INSERT INTO items (id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at)
             VALUES (?1, ?2, ?3, NULL, 'note', NULL, NULL, ?4, ?4)",
            params![item_id, title, body, ts],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO chunks (id, item_id, attachment_id, chunk_index, content)
             VALUES (?1, ?2, NULL, 0, ?3)",
            params![chunk_id, item_id, body],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO embeddings (id, chunk_id, model, dim, vector)
             VALUES (?1, ?2, 'smoke-64d', ?3, ?4)",
            params![emb_id, chunk_id, EMBEDDING_DIM as i64, encode_f32_le(&synthetic_vector(i))],
        )
        .unwrap();
        if i % 50 == 0 {
            tx.execute(
                "INSERT INTO booking_fields (
                     id, item_id, kind, vendor, reference_code, origin, destination,
                     event_date, location, amount_cents, currency, raw_json, confidence,
                     user_verified, created_at, updated_at
                 ) VALUES (?1, ?2, 'train', 'RailCo', 'PNR100', 'Mumbai', 'Delhi', '2027-03-14', NULL, 100000, 'INR', NULL, 0.9, 0, ?3, ?3)",
                params![format!("booking-{i:04}"), item_id, ts],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    drop(conn);

    // Cold re-open + search checks with generous debug-mode bounds.
    let start = Instant::now();
    let reopened = Store::open(&AppPaths::resolve(Some(&data_dir)).unwrap()).unwrap();
    assert!(start.elapsed().as_secs() < 5);

    let opts = SearchOptions::default();
    let query_vec = synthetic_vector(25);
    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();

    let kw_hits = keyword_search(&reopened, "train ticket delhi january", opts.limit).unwrap();
    assert!(!kw_hits.is_empty());

    let hyb_hits =
        hybrid_search(&reopened, "train ticket delhi january", Some(&query_vec), &opts).unwrap();
    assert!(!hyb_hits.is_empty());

    let smart_hits =
        smart_search(&reopened, "delhi march", Some(&query_vec), today, &opts).unwrap();
    assert!(!smart_hits.is_empty());
}
