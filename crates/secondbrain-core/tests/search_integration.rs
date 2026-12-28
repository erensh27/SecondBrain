use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::config::AppSettings;
use secondbrain_core::model::ModelClient;
use secondbrain_core::search::{
    cosine_similarity, hybrid_search, index_item_embeddings, keyword_search, sanitize_fts_query,
    EmbeddingIndexOutcome, MatchReason, SearchOptions,
};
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
            "secondbrain-search-{label}-{}-{unique}",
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

fn closed_port_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

fn create_item(store: &Store, title: &str, body: &str) -> String {
    store
        .create_item(NewItem {
            title: title.to_string(),
            body: body.to_string(),
            source_url: None,
            kind: "note".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap()
        .id
}

#[test]
fn keyword_search_matches_title_and_body() {
    let tmp = TempDir::new("kw-title-body");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let id = create_item(
        &store,
        "Rust Compiler Notes",
        "Borrow checker rules and lifetime elision guide.",
    );
    let _other = create_item(&store, "Grocery List", "milk eggs bread");

    let hits = keyword_search(&store, "lifetime elision", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0, id);
    assert!(hits[0].1.to_lowercase().contains("lifetime"));
}

#[test]
fn keyword_search_matches_attachment_chunk_with_random_filename() {
    let tmp = TempDir::new("kw-chunk");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let item_id = create_item(&store, "Upload", "");
    let src = tmp.path.join("scan_99381.pdf");
    fs::write(&src, b"placeholder pdf bytes").unwrap();
    let att = store
        .attach_file_copy(&item_id, &src, "application/pdf")
        .unwrap();
    store
        .replace_attachment_chunks(
            &item_id,
            &att.id,
            &["train ticket delhi january confirmed".to_string()],
        )
        .unwrap();

    let hits = keyword_search(&store, "train ticket delhi january", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0, item_id);
    assert!(hits[0].1.to_lowercase().contains("delhi"));
}

#[test]
fn fts_triggers_sync_on_update_and_delete() {
    let tmp = TempDir::new("fts-triggers");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let id = create_item(&store, "Initial Alpha", "body");
    assert_eq!(keyword_search(&store, "Alpha", 10).unwrap().len(), 1);

    store
        .update_item(
            &id,
            UpdateItem {
                title: Some("Updated Omega".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(keyword_search(&store, "Alpha", 10).unwrap().is_empty());
    assert_eq!(keyword_search(&store, "Omega", 10).unwrap().len(), 1);

    store.delete_item(&id).unwrap();
    assert!(keyword_search(&store, "Omega", 10).unwrap().is_empty());
}

#[test]
fn semantic_search_surfaces_zero_lexical_overlap_hit() {
    let tmp = TempDir::new("semantic");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let id_target = create_item(&store, "Quarterly Filing", "tax documents");
    let chunks_target = store
        .replace_item_chunks(&id_target, &["annual revenue ledger summary".to_string()])
        .unwrap();
    store
        .upsert_chunk_embedding(&chunks_target[0].id, "embed-v1", &[1.0, 0.0, 0.0])
        .unwrap();

    let id_other = create_item(&store, "Recipe", "pasta sauce");
    let chunks_other = store
        .replace_item_chunks(&id_other, &["tomato basil garlic".to_string()])
        .unwrap();
    store
        .upsert_chunk_embedding(&chunks_other[0].id, "embed-v1", &[0.0, 1.0, 0.0])
        .unwrap();

    let hits = hybrid_search(
        &store,
        "zzzznooverlap",
        Some(&[0.99, 0.01, 0.0]),
        &SearchOptions::default(),
    )
    .unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].item_id, id_target);
    assert_eq!(hits[0].match_reason, MatchReason::Semantic);
    assert!(hits[0].keyword_rank.is_none());
    assert_eq!(hits[0].semantic_rank, Some(1));
    assert!(hits[0].snippet.contains("annual revenue ledger summary"));
}

#[test]
fn hybrid_rrf_promotes_items_in_both_lists() {
    let tmp = TempDir::new("rrf-hybrid");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let id_a = create_item(&store, "Travel Booking", "flight itinerary");
    let id_b = create_item(&store, "Travel Packing", "flight checklist");
    let id_c = create_item(&store, "Unrelated Title", "different text");

    let chunks_a = store
        .replace_item_chunks(&id_a, &["airport boarding pass".to_string()])
        .unwrap();
    let chunks_c = store
        .replace_item_chunks(&id_c, &["shuttle departure gate".to_string()])
        .unwrap();

    store
        .upsert_chunk_embedding(&chunks_a[0].id, "embed-v1", &[1.0, 0.0])
        .unwrap();
    store
        .upsert_chunk_embedding(&chunks_c[0].id, "embed-v1", &[1.0, 0.0])
        .unwrap();

    let hits = hybrid_search(
        &store,
        "flight",
        Some(&[1.0, 0.0]),
        &SearchOptions::default(),
    )
    .unwrap();
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0].item_id, id_a);
    assert_eq!(hits[0].match_reason, MatchReason::Hybrid);
    assert!(hits[0].keyword_rank.is_some());
    assert!(hits[0].semantic_rank.is_some());
    assert!(hits[0].score > hits[1].score);

    // Ensure id_b (keyword only) and id_c (semantic only) are also present.
    assert!(hits.iter().any(|h| h.item_id == id_b && h.match_reason == MatchReason::Keyword));
    assert!(hits.iter().any(|h| h.item_id == id_c && h.match_reason == MatchReason::Semantic));
}

#[test]
fn offline_keyword_only_fallback_works() {
    let tmp = TempDir::new("offline-kw");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let id = create_item(&store, "Meeting Agenda", "budget review q4");
    let hits = hybrid_search(&store, "budget review", None, &SearchOptions::default()).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item_id, id);
    assert_eq!(hits[0].match_reason, MatchReason::Keyword);
    assert!(hits[0].semantic_rank.is_none());
}

#[test]
fn query_sanitizer_handles_special_chars_and_empty() {
    let tmp = TempDir::new("sanitizer");
    let store = Store::open(&tmp.app_paths()).unwrap();
    create_item(&store, "Delhi March Plan", "train schedule");

    assert_eq!(sanitize_fts_query(""), None);
    assert_eq!(sanitize_fts_query("   "), None);
    assert_eq!(sanitize_fts_query("---()"), None);

    for q in ["", "   ", "unclosed \"quote", "delhi: (march) -test", "---()"] {
        let res = keyword_search(&store, q, 10);
        assert!(res.is_ok(), "query {q:?} failed: {res:?}");
    }
}

#[test]
fn cosine_similarity_handles_mismatch_and_zero_norm() {
    assert_eq!(cosine_similarity(&[], &[]), None);
    assert_eq!(cosine_similarity(&[1.0, 2.0], &[1.0]), None);
    assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), None);
    assert_eq!(cosine_similarity(&[f32::NAN, 1.0], &[1.0, 0.0]), None);

    let same = cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]).unwrap();
    assert!((same - 1.0).abs() < 1e-6);

    let ortho = cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).unwrap();
    assert!(ortho.abs() < 1e-6);
}

#[test]
fn index_item_embeddings_handles_offline_gracefully() {
    let tmp = TempDir::new("index-offline");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let id = create_item(&store, "Offline Note", "some searchable body text");

    let settings = AppSettings {
        base_url: closed_port_url(),
        chat_model: None,
        embedding_model: Some("local-embed".to_string()),
        api_key: None,
        timeout_ms: 2_000,
    };
    let client = ModelClient::new(&settings).unwrap();
    let outcome = index_item_embeddings(&store, &client, &id).unwrap();
    assert!(matches!(outcome, EmbeddingIndexOutcome::Unavailable { .. }));
}
