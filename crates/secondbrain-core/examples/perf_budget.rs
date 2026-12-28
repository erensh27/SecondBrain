use std::fs;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use rusqlite::{params, Connection};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::bookings::smart_search;
use secondbrain_core::config::CategorySpec;
use secondbrain_core::search::{hybrid_search, keyword_search, SearchOptions};
use secondbrain_core::store::{encode_f32_le, Store};

const ITEM_COUNT: usize = 10_000;
const BOOKING_COUNT: usize = 250;
const EMBEDDING_COUNT: usize = 10_000;
const EMBEDDING_DIM: usize = 64;
const WARMUP_ITERS: usize = 5;
const TIMED_ITERS: usize = 20;

const COLD_START_BUDGET_MS: f64 = 400.0;
const SEARCH_BUDGET_MS: f64 = 50.0;
const RSS_BUDGET_MB: f64 = 150.0;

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
            "secondbrain-perf-{label}-{}-{unique}",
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
    let mut vec = Vec::with_capacity(EMBEDDING_DIM);
    for d in 0..EMBEDDING_DIM {
        let v = (((seed * 31 + d * 17) % 101) as f32) / 100.0;
        vec.push(v);
    }
    vec
}

fn seed_dataset(paths: &AppPaths) {
    let store = Store::open(paths).unwrap();
    let cats = store
        .sync_categories(&[
            CategorySpec {
                name: "Notes".to_string(),
                description: "Personal notes".to_string(),
                examples: vec![],
                color: Some("#3B82F6".to_string()),
            },
            CategorySpec {
                name: "Bookings".to_string(),
                description: "Tickets and reservations".to_string(),
                examples: vec![],
                color: Some("#10B981".to_string()),
            },
            CategorySpec {
                name: "Reading".to_string(),
                description: "Saved articles".to_string(),
                examples: vec![],
                color: Some("#8B5CF6".to_string()),
            },
            CategorySpec {
                name: "Tasks".to_string(),
                description: "Actionable items".to_string(),
                examples: vec![],
                color: Some("#F59E0B".to_string()),
            },
            CategorySpec {
                name: "Reference".to_string(),
                description: "Guides and lookup".to_string(),
                examples: vec![],
                color: Some("#6B7280".to_string()),
            },
        ])
        .unwrap();
    let cat_ids: Vec<String> = cats.into_iter().map(|c| c.id).collect();
    drop(store);

    let mut conn = Connection::open(paths.database_path()).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")
        .unwrap();

    let tx = conn.transaction().unwrap();
    let ts = "2026-12-28T12:00:00Z";
    for i in 0..ITEM_COUNT {
        let item_id = format!("item-{i:05}");
        let chunk_id = format!("chunk-{i:05}");
        let emb_id = format!("emb-{i:05}");
        let cat_id = &cat_ids[i % cat_ids.len()];
        let is_delhi_jan = i % 50 == 0;
        let title = if is_delhi_jan {
            format!("Travel ticket delhi january #{i}")
        } else {
            format!("Knowledge note #{i} on topic {}", i % 40)
        };
        let body = if is_delhi_jan {
            format!("train ticket delhi january confirmed booking ref TR{i:05}")
        } else {
            format!(
                "Captured local note entry {i} covering architecture, planning, and reference details."
            )
        };
        let url = if i % 4 == 0 {
            Some(format!("https://example.org/entry/{i}"))
        } else {
            None
        };

        tx.execute(
            "INSERT INTO items (id, title, body, source_url, kind, category_id, category_confidence, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'note', ?5, 0.85, ?6, ?6)",
            params![item_id, title, body, url, cat_id, ts],
        )
        .unwrap();

        tx.execute(
            "INSERT INTO chunks (id, item_id, attachment_id, chunk_index, content)
             VALUES (?1, ?2, NULL, 0, ?3)",
            params![chunk_id, item_id, body],
        )
        .unwrap();

        if i < EMBEDDING_COUNT {
            let blob = encode_f32_le(&synthetic_vector(i));
            tx.execute(
                "INSERT INTO embeddings (id, chunk_id, model, dim, vector)
                 VALUES (?1, ?2, 'bench-64d', ?3, ?4)",
                params![emb_id, chunk_id, EMBEDDING_DIM as i64, blob],
            )
            .unwrap();
        }

        if i < BOOKING_COUNT {
            let (origin, dest, date) = if i % 5 == 0 {
                ("Mumbai", "Delhi", "2027-03-14")
            } else if i % 5 == 1 {
                ("Bengaluru", "Delhi", "2027-01-18")
            } else {
                ("Pune", "Chennai", "2027-02-09")
            };
            let b_id = format!("booking-{i:05}");
            let ref_code = format!("PNR{i:05}");
            tx.execute(
                "INSERT INTO booking_fields (
                     id, item_id, kind, vendor, reference_code, origin, destination,
                     event_date, location, amount_cents, currency, raw_json, confidence,
                     user_verified, created_at, updated_at
                 ) VALUES (?1, ?2, 'train', 'RailCo', ?3, ?4, ?5, ?6, NULL, 150000, 'INR', NULL, 0.9, 0, ?7, ?7)",
                params![b_id, item_id, ref_code, origin, dest, date, ts],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64) * p).ceil() as usize;
    let clamped = idx.saturating_sub(1).min(sorted.len() - 1);
    sorted[clamped]
}

fn bench<F>(mut f: F) -> (f64, f64, f64)
where
    F: FnMut(),
{
    for _ in 0..WARMUP_ITERS {
        f();
    }
    let mut samples = Vec::with_capacity(TIMED_ITERS);
    for _ in 0..TIMED_ITERS {
        let start = Instant::now();
        f();
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p50 = percentile(&samples, 0.50);
    let p95 = percentile(&samples, 0.95);
    let max = *samples.last().unwrap_or(&0.0);
    (p50, p95, max)
}

#[cfg(target_os = "linux")]
fn read_rss_mb() -> Option<f64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: f64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024.0);
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn read_rss_mb() -> Option<f64> {
    None
}

fn status_label(pass: bool) -> &'static str {
    if pass {
        "PASS"
    } else {
        "FAIL"
    }
}

fn main() {
    let tmp = TempDir::new("budget");
    let data_dir = tmp.path.join("data");
    let paths = AppPaths::new(data_dir.clone()).unwrap();
    let seed_start = Instant::now();
    seed_dataset(&paths);
    let seed_ms = seed_start.elapsed().as_secs_f64() * 1000.0;

    // Cold start: AppPaths::resolve + Store::open on populated 10k DB.
    let cold_start = Instant::now();
    let resolved = AppPaths::resolve(Some(&data_dir)).unwrap();
    let store = Store::open(&resolved).unwrap();
    let cold_start_ms = cold_start.elapsed().as_secs_f64() * 1000.0;

    let query_vec = synthetic_vector(42);
    let opts = SearchOptions::default();
    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();

    let kw = bench(|| {
        let hits = keyword_search(&store, "train ticket delhi january", opts.limit).unwrap();
        assert!(!hits.is_empty());
    });
    let hyb = bench(|| {
        let hits =
            hybrid_search(&store, "train ticket delhi january", Some(&query_vec), &opts).unwrap();
        assert!(!hits.is_empty());
    });
    let smart = bench(|| {
        let hits = smart_search(&store, "delhi march", Some(&query_vec), today, &opts).unwrap();
        assert!(!hits.is_empty());
    });

    let rss_mb = read_rss_mb();

    println!("# SecondBrain Performance Benchmark Results");
    println!();
    println!(
        "Dataset: {ITEM_COUNT} items, {BOOKING_COUNT} booking_fields rows, {EMBEDDING_COUNT} chunks with {EMBEDDING_DIM}-dim f32 embeddings (seed time: {seed_ms:.1} ms)"
    );
    println!("Iterations: {WARMUP_ITERS} warmup, {TIMED_ITERS} timed per query mode");
    println!();
    println!("| Metric | Budget | Measured | Status |");
    println!("| --- | --- | --- | --- |");
    println!(
        "| Cold start (`AppPaths::resolve` + `Store::open`) | < {COLD_START_BUDGET_MS:.0} ms | {cold_start_ms:.2} ms | {} |",
        status_label(cold_start_ms < COLD_START_BUDGET_MS)
    );
    println!(
        "| `keyword_search` (p50 / p95 / max) | p95 < {SEARCH_BUDGET_MS:.0} ms | {:.2} / {:.2} / {:.2} ms | {} |",
        kw.0,
        kw.1,
        kw.2,
        status_label(kw.1 < SEARCH_BUDGET_MS)
    );
    println!(
        "| `hybrid_search` (p50 / p95 / max) | p95 < {SEARCH_BUDGET_MS:.0} ms | {:.2} / {:.2} / {:.2} ms | {} |",
        hyb.0,
        hyb.1,
        hyb.2,
        status_label(hyb.1 < SEARCH_BUDGET_MS)
    );
    println!(
        "| `smart_search` (p50 / p95 / max) | p95 < {SEARCH_BUDGET_MS:.0} ms | {:.2} / {:.2} / {:.2} ms | {} |",
        smart.0,
        smart.1,
        smart.2,
        status_label(smart.1 < SEARCH_BUDGET_MS)
    );
    match rss_mb {
        Some(rss) => println!(
            "| Idle RSS (`VmRSS`) | < {RSS_BUDGET_MB:.0} MB | {rss:.2} MB | {} |",
            status_label(rss < RSS_BUDGET_MB)
        ),
        None => println!("| Idle RSS (`VmRSS`) | < {RSS_BUDGET_MB:.0} MB | N/A | N/A |"),
    }
}
