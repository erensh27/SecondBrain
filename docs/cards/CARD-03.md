# CARD-03: Categories, Config & Local Model Client

## Goal

Implement user-editable `categories.yaml` loading and ID-preserving SQLite sync, `settings.json` persistence, a blocking OpenAI-compatible local model client with graceful offline degradation, category correction with preference recording, and `reclassify_all` — all verified 100% offline with a local `TcpListener` mock server.

## Checklist Mapping

- `ROADMAP.md` rows **3 & 8**: Categories, config & local model client (`CARD-03`).

## Concrete Behavior & API/Schema Contract

### 1. Dependencies (`crates/secondbrain-core/Cargo.toml` and `DEPENDENCIES.md`)

- `serde` with `features = ["derive"]` (MIT OR Apache-2.0)
- `serde_json` (MIT OR Apache-2.0)
- `serde_yaml_ng` (MIT)
- `reqwest` with `default-features = false, features = ["blocking", "json", "rustls-tls"]` (MIT OR Apache-2.0)

Record exact `Cargo.lock` versions, SPDX license identifiers, and purposes in `DEPENDENCIES.md`.

### 2. Error Variants (`crates/secondbrain-core/src/error.rs`)

Add minimal variants needed by `config` and `model`:

- `Config(String)` — `#[error("Configuration error: {0}")]`
- `Model(String)` — `#[error("Model error: {0}")]`

### 3. `config` Module (`crates/secondbrain-core/src/config/`)

Export `pub mod config;` from `crates/secondbrain-core/src/lib.rs`:

- `config/categories.rs`:
  - `CategorySpec`: `name: String`, `description: String`, `examples: Vec<String>` (`#[serde(default)]`), `color: Option<String>`.
  - `CategoriesFile`: `categories: Vec<CategorySpec>`.
  - `default_categories_yaml() -> &'static str` — concise starter template with a few general personal knowledge categories (e.g. `Notes`, `Bookings & Receipts`, `Reading`, `Tasks`, `Reference`), each having a one-line description, examples, and hex color.
  - `categories_path(paths: &AppPaths) -> PathBuf` — returns `paths.data_dir().join("categories.yaml")`.
  - `ensure_default_categories_file(paths: &AppPaths) -> Result<PathBuf>` — calls `paths.ensure_dirs()?`, writes `default_categories_yaml()` **only** if file does not exist; never overwrites existing file.
  - `parse_categories_yaml(raw: &str) -> Result<Vec<CategorySpec>>`:
    - Validates `name` is non-empty after trim.
    - Validates `description` is non-empty after trim.
    - Rejects duplicate `name` values case-insensitively with `Err(SecondBrainError::Config(_))`.
    - Validates optional `color` if present is `#RRGGBB` hex (7 chars, `#` followed by 6 ASCII hex digits).
  - `load_categories_file(path: &Path) -> Result<Vec<CategorySpec>>`.

- `config/settings.rs`:
  - `AppSettings` (`#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]`):
    - `base_url: String` (default `"http://127.0.0.1:11434"`)
    - `chat_model: Option<String>` (default `None`)
    - `embedding_model: Option<String>` (default `None`)
    - `api_key: Option<String>` (default `None`)
    - `timeout_ms: u64` (default `15000`)
  - Manual `Debug` impl on `AppSettings` that redacts `api_key` as `Some("[REDACTED]")` when present.
  - `settings_path(paths: &AppPaths) -> PathBuf` — returns `paths.data_dir().join("settings.json")`.
  - `AppSettings::load(paths: &AppPaths) -> Result<Self>` — returns `Self::default()` if file does not exist; otherwise parses and validates (`base_url` non-empty, `timeout_ms > 0`).
  - `AppSettings::save(&self, paths: &AppPaths) -> Result<()>` — ensures dirs, writes pretty JSON atomically (temp file + rename).

### 4. Store Extensions (`crates/secondbrain-core/src/store/mod.rs`)

Add structs:

- `Category`: `id: String`, `name: String`, `description: String`, `examples: Vec<String>`, `color: Option<String>`, `created_at: String`, `updated_at: String`.
- `ClassificationPreference`: `id: String`, `signal: String`, `category_id: String`, `weight: f64`, `created_at: String`, `updated_at: String`.

Add methods on `Store`:

- `sync_categories(&self, specs: &[CategorySpec]) -> Result<Vec<Category>>`
  - Matches existing rows in `categories` case-insensitively by `name`.
  - Existing matched rows keep their `id` (preserving item & preference FKs) and update `name`, `description`, `examples_json`, `color`, `updated_at`.
  - New specs insert with a fresh UUID v4.
  - Does **not** delete existing categories omitted from `specs` (keeps existing item FKs safe).
  - Returns all categories ordered by `name ASC`.
- `list_categories(&self) -> Result<Vec<Category>>` (ordered by `name ASC`).
- `get_category(&self, id: &str) -> Result<Category>` (`NotFound` if missing).
- `list_classification_preferences(&self) -> Result<Vec<ClassificationPreference>>` (ordered by `weight DESC, signal ASC`).
- `correct_item_category(&self, item_id: &str, new_category_id: &str) -> Result<(Item, ClassificationPreference)>`
  - Verifies item and category exist (`NotFound` otherwise).
  - Updates `items.category_id = new_category_id`, `category_confidence = 1.0`, `updated_at = now`.
  - Computes a deterministic signal from the item (`domain:<host>`, else `title:<first-normalized-token>`, else `kind:<item.kind>`).
  - If a row in `classification_preferences` already exists with matching `(signal, new_category_id)`, increments `weight` by `1.0` and updates `updated_at`. Otherwise inserts a new row with `weight = 1.0`.
  - Returns the updated `Item` and the created/updated `ClassificationPreference`.

### 5. Local Model Client (`crates/secondbrain-core/src/model/mod.rs`)

Export `pub mod model;` from `crates/secondbrain-core/src/lib.rs`:

- Structs:
  - `ConnectionStatus`: `reachable: bool`, `latency_ms: Option<u64>`, `models: Vec<String>`, `error: Option<String>`.
  - `ClassificationResult`: `category_id: String`, `category_name: String`, `confidence: f64` (clamped/validated in `0.0..=1.0`), `rationale: String`.
  - `ClassificationOutcome`:
    - `Classified(ClassificationResult)`
    - `Unavailable { reason: String }`
  - `ReclassifySummary`: `updated: usize`, `skipped: usize`, `failed: usize`, `offline: bool`.
  - `ModelClient` holding normalized `base_url`, `chat_model`, `embedding_model`, optional `api_key`, and configured blocking `reqwest::Client` (timeout = `settings.timeout_ms`). Implement manual `Debug` redacting `api_key`.
- Methods on `ModelClient`:
  - `new(settings: &AppSettings) -> Result<Self>` — validates `base_url` and builds client.
  - `test_connection(&self) -> ConnectionStatus` — sends `GET {base_url}/v1/models`. Parses OpenAI-style `{ "data": [{ "id": "..." }] }`. On transport/HTTP/parse failure, returns `reachable: false` with a clear plain-English `error` message (never including `api_key`).
  - `classify_item(&self, text: &str, categories: &[Category], preferences: &[ClassificationPreference]) -> Result<ClassificationOutcome>`:
    - Returns `Err(SecondBrainError::Config(_))` if `categories` is empty.
    - Sends `POST {base_url}/v1/chat/completions` with a prompt listing the allowed category names/descriptions/examples and any matching preference hints, asking for JSON `{ "category": "...", "confidence": 0.0..1.0, "rationale": "..." }`.
    - On network/connect/timeout error, returns `Ok(ClassificationOutcome::Unavailable { reason })`.
    - On response: parses the assistant message content (supporting raw JSON or JSON fenced in ```` ```json ... ``` ````), matches `category` case-insensitively against `categories`, validates `confidence` is finite and within `0.0..=1.0` (returns `Err(SecondBrainError::Model(_))` if category is not in `categories` or confidence is invalid/NaN).
  - `embed_texts(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>`:
    - If `texts` is empty, returns `Ok(Vec::new())` without making an HTTP request.
    - Sends `POST {base_url}/v1/embeddings` with `{ "model": ..., "input": texts }`.
    - Parses `{ "data": [{ "index": 0, "embedding": [...] }, ...] }`, sorts by `index`, verifies output count matches `texts.len()`.
- Free function:
  - `reclassify_all(store: &Store, client: &ModelClient) -> Result<ReclassifySummary>`:
    - Loads `categories` and `preferences` from `store` and iterates through all items (paginating cleanly in batches).
    - If `classify_item` returns `Unavailable`, sets `offline = true`, counts remaining items as `skipped`, and stops making further HTTP calls immediately.
    - On `Classified(res)`, updates the item's `category_id` and `category_confidence` and increments `updated`.
    - On per-item model parse/validation error, increments `failed` and continues.

## Edge Cases

1. `categories.yaml` with empty `name`, empty `description`, duplicate names differing only in case, or invalid hex color must fail validation.
2. `ensure_default_categories_file` must NOT overwrite an existing user-modified `categories.yaml`.
3. `sync_categories` must preserve existing `category.id` UUIDs when names match case-insensitively so linked items stay linked.
4. `AppSettings` `Debug` output must never reveal `api_key`.
5. `ModelClient` hitting a closed port must return `ConnectionStatus { reachable: false, error: Some(_), .. }` and `ClassificationOutcome::Unavailable { .. }` cleanly without panicking.
6. Model returning a category name not in the user's configured list must be rejected with `Err(SecondBrainError::Model(_))`.
7. `embed_texts(&[])` must return `Ok(vec![])` without hitting the network.
8. `reclassify_all` hitting an offline endpoint must short-circuit (`offline: true`) and preserve existing item categories.
9. Calling `correct_item_category` twice on the same item/category must increment the existing preference `weight` rather than creating duplicate rows.

## Non-Goals

- No UI settings screen or category picker (CARD-10).
- No embedding storage/search/RRF (CARD-05).
- No PDF/OCR extraction feeding into classification (CARD-04).
- No external network calls in any test.

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/model_and_config_integration.rs` using a local `std::net::TcpListener` mock HTTP server bound to `127.0.0.1:0`:

1. `categories_yaml_parse_and_validation` — valid YAML parses cleanly; empty name, empty description, case-insensitive duplicate name, and invalid color all return `Err(SecondBrainError::Config(_))`.
2. `default_categories_file_created_and_never_overwritten` — writes default template when missing; user edits file; second call preserves user edits byte-for-byte.
3. `sync_categories_preserves_existing_ids` — syncs categories, creates an item linked to a category ID, re-syncs with updated description and casing, asserts category ID is unchanged and item FK still points to it.
4. `settings_round_trip_and_api_key_redacted` — saves and loads `AppSettings` with an `api_key`, verifies equality, verifies `format!("{settings:?}")` does not contain the secret key string.
5. `model_client_test_connection_reachable_and_unreachable` — hits mock `/v1/models` (`reachable == true`, lists model IDs, `latency_ms.is_some()`); hits closed port (`reachable == false`, human-readable error).
6. `model_client_classify_constrained_to_user_categories` — valid mock JSON matches user category case-insensitively and maps to its `id`; hallucinated/unknown category name returns `Err(SecondBrainError::Model(_))`.
7. `model_client_classify_offline_degrades_gracefully` — closed port returns `Ok(ClassificationOutcome::Unavailable { .. })`.
8. `correct_item_category_records_and_increments_preference` — corrects an item twice, asserts `category_confidence == 1.0`, asserts one preference row with `weight == 2.0`.
9. `reclassify_all_updates_and_handles_offline` — verifies `updated` count against mock server honoring stored preferences, and verifies `offline == true` + unchanged categories against a closed port.
10. `model_client_embed_texts_parses_and_handles_empty` — empty input returns `Ok(vec![])`; mock `/v1/embeddings` out-of-order `index` entries are returned sorted as `Vec<Vec<f32>>`.

Verification commands:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] `serde`, `serde_json`, `serde_yaml_ng`, and `reqwest` (`blocking`, `json`, `rustls-tls`) added and recorded with exact `Cargo.lock` versions and permissive SPDX licenses in `DEPENDENCIES.md`.
- [ ] `config::categories`, `config::settings`, `model`, and `Store` category/preference APIs match contract above.
- [ ] `api_key` is redacted in `Debug` output and never logged or echoed in errors.
- [ ] Offline model endpoint never breaks item capture/storage and cleanly reports `Unavailable`/`offline`.
- [ ] All 10 new integration tests plus existing 18 tests pass offline under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
