use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::config::{
    categories_path, default_categories_yaml, ensure_default_categories_file, parse_categories_yaml,
    AppSettings, CategorySpec,
};
use secondbrain_core::error::SecondBrainError;
use secondbrain_core::model::{reclassify_all, ClassificationOutcome, ModelClient};
use secondbrain_core::store::{NewItem, Store};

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
            "secondbrain-model-{label}-{}-{unique}",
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

fn spawn_mock_server<F>(max_requests: usize, handler: F) -> (String, thread::JoinHandle<()>)
where
    F: Fn(&str, &str) -> (u16, String) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..max_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 16 * 1024];
            let Ok(n) = stream.read(&mut buf) else {
                break;
            };
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let (status, resp_body) = handler(first_line, body);
            let reason = if status == 200 { "OK" } else { "ERROR" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}"), handle)
}

fn settings_for(base_url: String) -> AppSettings {
    AppSettings {
        base_url,
        chat_model: Some("local-chat".to_string()),
        embedding_model: Some("local-embed".to_string()),
        api_key: None,
        timeout_ms: 3_000,
    }
}

#[test]
fn categories_yaml_parse_and_validation() {
    let valid = parse_categories_yaml(default_categories_yaml()).unwrap();
    assert!(!valid.is_empty());

    let empty_name = r#"
categories:
  - name: "   "
    description: Valid description
"#;
    assert!(matches!(
        parse_categories_yaml(empty_name).unwrap_err(),
        SecondBrainError::Config(_)
    ));

    let empty_desc = r#"
categories:
  - name: Notes
    description: "   "
"#;
    assert!(matches!(
        parse_categories_yaml(empty_desc).unwrap_err(),
        SecondBrainError::Config(_)
    ));

    let dup_case = r#"
categories:
  - name: Notes
    description: First
  - name: notes
    description: Duplicate
"#;
    assert!(matches!(
        parse_categories_yaml(dup_case).unwrap_err(),
        SecondBrainError::Config(_)
    ));

    let bad_color = r#"
categories:
  - name: Notes
    description: First
    color: "blue"
"#;
    assert!(matches!(
        parse_categories_yaml(bad_color).unwrap_err(),
        SecondBrainError::Config(_)
    ));
}

#[test]
fn default_categories_file_created_and_never_overwritten() {
    let tmp = TempDir::new("default-cats");
    let paths = tmp.app_paths();

    let path = ensure_default_categories_file(&paths).unwrap();
    assert_eq!(path, categories_path(&paths));
    assert!(path.exists());

    let user_content = "categories:\n  - name: Custom\n    description: User edited\n";
    fs::write(&path, user_content).unwrap();

    let path_again = ensure_default_categories_file(&paths).unwrap();
    assert_eq!(path_again, path);
    assert_eq!(fs::read_to_string(&path).unwrap(), user_content);
}

#[test]
fn sync_categories_preserves_existing_ids() {
    let tmp = TempDir::new("sync-cats");
    let store = Store::open(&tmp.app_paths()).unwrap();

    let initial = vec![CategorySpec {
        name: "Notes".to_string(),
        description: "Original description".to_string(),
        examples: vec!["Idea".to_string()],
        color: Some("#112233".to_string()),
    }];
    let synced = store.sync_categories(&initial).unwrap();
    assert_eq!(synced.len(), 1);
    let original_id = synced[0].id.clone();

    let item = store
        .create_item(NewItem {
            title: "My note".to_string(),
            body: "body".to_string(),
            source_url: None,
            kind: "note".to_string(),
            category_id: Some(original_id.clone()),
            category_confidence: Some(0.9),
        })
        .unwrap();

    let updated_specs = vec![
        CategorySpec {
            name: "NOTES".to_string(),
            description: "Updated description".to_string(),
            examples: vec!["Meeting".to_string()],
            color: Some("#445566".to_string()),
        },
        CategorySpec {
            name: "Reading".to_string(),
            description: "Saved articles".to_string(),
            examples: vec![],
            color: None,
        },
    ];
    let resynced = store.sync_categories(&updated_specs).unwrap();
    assert_eq!(resynced.len(), 2);

    let preserved = store.get_category(&original_id).unwrap();
    assert_eq!(preserved.name, "NOTES");
    assert_eq!(preserved.description, "Updated description");

    let fetched_item = store.get_item(&item.id).unwrap();
    assert_eq!(fetched_item.category_id.as_deref(), Some(original_id.as_str()));
}

#[test]
fn settings_round_trip_and_api_key_redacted() {
    let tmp = TempDir::new("settings");
    let paths = tmp.app_paths();

    let secret = "sk-super-secret-value-12345";
    let settings = AppSettings {
        base_url: "http://127.0.0.1:12345".to_string(),
        chat_model: Some("model-a".to_string()),
        embedding_model: Some("embed-b".to_string()),
        api_key: Some(secret.to_string()),
        timeout_ms: 8_000,
    };
    settings.save(&paths).unwrap();

    let loaded = AppSettings::load(&paths).unwrap();
    assert_eq!(loaded, settings);

    let dbg = format!("{loaded:?}");
    assert!(!dbg.contains(secret));
    assert!(dbg.contains("[REDACTED]"));
}

#[test]
fn model_client_test_connection_reachable_and_unreachable() {
    let (url, handle) = spawn_mock_server(1, |first_line, _body| {
        assert!(first_line.starts_with("GET /v1/models "));
        (
            200,
            r#"{"data":[{"id":"local-chat"},{"id":"local-embed"}]}"#.to_string(),
        )
    });

    let client = ModelClient::new(&settings_for(url)).unwrap();
    let status = client.test_connection();
    handle.join().unwrap();

    assert!(status.reachable);
    assert!(status.latency_ms.is_some());
    assert_eq!(status.models, vec!["local-chat", "local-embed"]);
    assert!(status.error.is_none());

    let offline_client = ModelClient::new(&settings_for(closed_port_url())).unwrap();
    let offline = offline_client.test_connection();
    assert!(!offline.reachable);
    assert!(offline.error.is_some());
}

#[test]
fn model_client_classify_constrained_to_user_categories() {
    let tmp = TempDir::new("classify");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let cats = store
        .sync_categories(&[
            CategorySpec {
                name: "Notes".to_string(),
                description: "Personal notes".to_string(),
                examples: vec![],
                color: None,
            },
            CategorySpec {
                name: "Reading".to_string(),
                description: "Saved articles".to_string(),
                examples: vec![],
                color: None,
            },
        ])
        .unwrap();
    let reading = cats.iter().find(|c| c.name == "Reading").unwrap();

    let (url, handle) = spawn_mock_server(2, |first_line, _body| {
        assert!(first_line.starts_with("POST /v1/chat/completions "));
        // First response: valid category with different casing inside markdown fence.
        // Second response: hallucinated category not in user list.
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let idx = COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if idx == 0 {
            (
                200,
                r#"{"choices":[{"message":{"content":"```json\n{\"category\":\"reading\",\"confidence\":0.88,\"rationale\":\"essay link\"}\n```"}}]}"#
                    .to_string(),
            )
        } else {
            (
                200,
                r#"{"choices":[{"message":{"content":"{\"category\":\"Invented\",\"confidence\":0.5,\"rationale\":\"hallucinated\"}"}}]}"#
                    .to_string(),
            )
        }
    });

    let client = ModelClient::new(&settings_for(url)).unwrap();
    let outcome = client.classify_item("Great essay", &cats, &[]).unwrap();
    match outcome {
        ClassificationOutcome::Classified(res) => {
            assert_eq!(res.category_id, reading.id);
            assert_eq!(res.category_name, "Reading");
            assert!((res.confidence - 0.88).abs() < 1e-6);
        }
        ClassificationOutcome::Unavailable { reason } => panic!("unexpected offline: {reason}"),
    }

    let err = client.classify_item("Bad response", &cats, &[]).unwrap_err();
    handle.join().unwrap();
    assert!(matches!(err, SecondBrainError::Model(_)));
}

#[test]
fn model_client_classify_offline_degrades_gracefully() {
    let tmp = TempDir::new("classify-offline");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let cats = store
        .sync_categories(&[CategorySpec {
            name: "Notes".to_string(),
            description: "Personal notes".to_string(),
            examples: vec![],
            color: None,
        }])
        .unwrap();

    let client = ModelClient::new(&settings_for(closed_port_url())).unwrap();
    let outcome = client.classify_item("Offline note", &cats, &[]).unwrap();
    assert!(matches!(outcome, ClassificationOutcome::Unavailable { .. }));
}

#[test]
fn correct_item_category_records_and_increments_preference() {
    let tmp = TempDir::new("correct-pref");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let cats = store
        .sync_categories(&[CategorySpec {
            name: "Reading".to_string(),
            description: "Articles".to_string(),
            examples: vec![],
            color: None,
        }])
        .unwrap();
    let cat_id = cats[0].id.clone();

    let item = store
        .create_item(NewItem {
            title: "Interesting post".to_string(),
            body: "body".to_string(),
            source_url: Some("https://www.Example.org/articles/1".to_string()),
            kind: "link".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap();

    let (updated1, pref1) = store.correct_item_category(&item.id, &cat_id).unwrap();
    assert_eq!(updated1.category_id.as_deref(), Some(cat_id.as_str()));
    assert_eq!(updated1.category_confidence, Some(1.0));
    assert_eq!(pref1.signal, "domain:example.org");
    assert_eq!(pref1.weight, 1.0);

    let (updated2, pref2) = store.correct_item_category(&item.id, &cat_id).unwrap();
    assert_eq!(updated2.category_confidence, Some(1.0));
    assert_eq!(pref2.id, pref1.id);
    assert_eq!(pref2.weight, 2.0);

    let prefs = store.list_classification_preferences().unwrap();
    assert_eq!(prefs.len(), 1);
    assert_eq!(prefs[0].weight, 2.0);
}

#[test]
fn reclassify_all_updates_and_handles_offline() {
    let tmp = TempDir::new("reclassify");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let cats = store
        .sync_categories(&[
            CategorySpec {
                name: "Notes".to_string(),
                description: "General notes".to_string(),
                examples: vec![],
                color: None,
            },
            CategorySpec {
                name: "Reading".to_string(),
                description: "Articles".to_string(),
                examples: vec![],
                color: None,
            },
        ])
        .unwrap();
    let reading_id = cats.iter().find(|c| c.name == "Reading").unwrap().id.clone();

    let item1 = store
        .create_item(NewItem {
            title: "Essay one".to_string(),
            body: "body".to_string(),
            source_url: Some("https://articles.example/1".to_string()),
            kind: "link".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap();
    let item2 = store
        .create_item(NewItem {
            title: "Essay two".to_string(),
            body: "body".to_string(),
            source_url: Some("https://articles.example/2".to_string()),
            kind: "link".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap();

    // Seed a preference signal that should be included in the prompt.
    store.correct_item_category(&item1.id, &reading_id).unwrap();

    let (url, handle) = spawn_mock_server(2, |_first_line, body| {
        assert!(body.contains("articles.example"));
        (
            200,
            r#"{"choices":[{"message":{"content":"{\"category\":\"Reading\",\"confidence\":0.91,\"rationale\":\"matches preference\"}"}}]}"#
                .to_string(),
        )
    });

    let client = ModelClient::new(&settings_for(url)).unwrap();
    let summary = reclassify_all(&store, &client).unwrap();
    handle.join().unwrap();
    assert_eq!(summary.updated, 2);
    assert_eq!(summary.skipped, 0);
    assert_eq!(summary.failed, 0);
    assert!(!summary.offline);

    assert_eq!(
        store.get_item(&item2.id).unwrap().category_id.as_deref(),
        Some(reading_id.as_str())
    );

    let offline_client = ModelClient::new(&settings_for(closed_port_url())).unwrap();
    let offline_summary = reclassify_all(&store, &offline_client).unwrap();
    assert!(offline_summary.offline);
    assert_eq!(offline_summary.updated, 0);
    assert_eq!(offline_summary.skipped, 2);
    // Existing categories remain unchanged.
    assert_eq!(
        store.get_item(&item1.id).unwrap().category_id.as_deref(),
        Some(reading_id.as_str())
    );
    assert_eq!(
        store.get_item(&item2.id).unwrap().category_id.as_deref(),
        Some(reading_id.as_str())
    );
}

#[test]
fn model_client_embed_texts_parses_and_handles_empty() {
    let (url, handle) = spawn_mock_server(1, |first_line, _body| {
        assert!(first_line.starts_with("POST /v1/embeddings "));
        // Return indices out of order to verify sorting.
        (
            200,
            r#"{"data":[{"index":1,"embedding":[3.0,4.0]},{"index":0,"embedding":[1.0,2.0]}]}"#
                .to_string(),
        )
    });

    let client = ModelClient::new(&settings_for(url)).unwrap();
    assert_eq!(client.embed_texts(&[]).unwrap(), Vec::<Vec<f32>>::new());

    let embeddings = client
        .embed_texts(&["first".to_string(), "second".to_string()])
        .unwrap();
    handle.join().unwrap();
    assert_eq!(embeddings, vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
}
