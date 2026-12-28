# ADR 0003: Local Model Access, Categories, and Classification

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1 (`CARD-03` and downstream model usage)

## Context

SecondBrain needs user-defined categories, an optional local OpenAI-compatible model endpoint for classification and embeddings, one-click category corrections that improve future classification, and full reclassification. Crucially:

1. No cloud service or external API is required.
2. When no local model server is running, item capture and storage must keep working without errors.
3. No API keys or secrets may ever appear in logs, error messages, or `Debug` output.
4. `secondbrain-core` should stay simple and avoid leaking an async runtime requirement into every caller.

## Decision

### 1. Blocking HTTP Client with `rustls`

Use `reqwest` with `default-features = false` and features `["blocking", "json", "rustls-tls"]` (MIT OR Apache-2.0):

- Keeps `secondbrain-core`'s API synchronous and straightforward to call and test.
- Uses `rustls` instead of system OpenSSL, preventing platform library drift.
- In CARD-10, the Tauri desktop shell can invoke blocking model calls via `spawn_blocking` without blocking the UI thread.

### 2. OpenAI-Compatible Endpoint Contract

Default endpoint configuration stored in `<data_dir>/settings.json`:

- `base_url`: defaults to `http://127.0.0.1:11434` (trailing slashes normalized).
- `chat_model`: `Option<String>`
- `embedding_model`: `Option<String>`
- `api_key`: `Option<String>` (redacted in `Debug` output; never logged or echoed in errors).
- `timeout_ms`: `u64` (default `15000`).

Endpoints used:

- `GET {base_url}/v1/models` — connection health check and model discovery.
- `POST {base_url}/v1/chat/completions` — structured JSON classification prompt requesting `category`, `confidence`, and `rationale`.
- `POST {base_url}/v1/embeddings` — batch text embeddings returning `Vec<Vec<f32>>`.

### 3. Offline-First Graceful Degradation

Model availability is never a precondition for saving notes, links, or attachments.

- `test_connection` returns a `ConnectionStatus` struct reporting `reachable`, `latency_ms`, `models`, and a human-readable `error` string when unreachable (never panics, never silently swallows failures).
- `classify_item` returns `ClassificationOutcome::Unavailable { reason }` on connection failure/timeout so callers can leave an item uncategorized cleanly without failing writes.
- `reclassify_all` detects offline state and reports it in its summary (`ReclassifySummary`) instead of aborting the app.

### 4. User-Editable `categories.yaml` Sync

- Stored at `<data_dir>/categories.yaml`.
- Parsed with `serde_yaml_ng` (MIT, maintained fork of `serde_yaml`).
- A clean default template is written **only** if `categories.yaml` does not exist; existing user files are never overwritten.
- Syncing into SQLite `categories` matches existing rows **case-insensitively by `name`** and preserves their `id` UUIDs so foreign keys on `items` and `classification_preferences` stay intact.
- Classification responses are strictly validated against the configured category list; any category name returned by the model that does not match a configured category is rejected.

### 5. Corrections and Preference Signals

- `Store::correct_item_category(item_id, new_category_id)` sets `items.category_id` and `category_confidence = 1.0`, and inserts or increments a row in `classification_preferences`.
- Signal extraction is deterministic and local:
  - If `source_url` has a valid host (lowercased, stripping leading `www.`), use `domain:<host>`.
  - Otherwise, use `title:<normalized-first-keyword>` (lowercased alphanumeric token, length >= 3) or fallback `kind:<item.kind>`.
- Stored preferences are serialized into the classification prompt as user-preferred examples so subsequent classifications and `reclassify_all` respect past corrections.

### 6. Permissive Crates Added for CARD-03

- `serde` (with `derive` feature) — MIT OR Apache-2.0
- `serde_json` — MIT OR Apache-2.0
- `serde_yaml_ng` — MIT
- `reqwest` (with `default-features = false`, `blocking`, `json`, `rustls-tls`) — MIT OR Apache-2.0

Exact resolved versions from `Cargo.lock` must be recorded in `DEPENDENCIES.md`.

## Consequences

### Positive

- Fully local, zero-cloud-dependency model integration.
- Deterministic, offline-safe unit/integration testing via a tiny `std::net::TcpListener` mock server.
- User edits to `categories.yaml` are respected and never clobbered.
- Corrections immediately take effect and feed back into future classifications.

### Trade-offs

- Blocking HTTP calls should be dispatched off the UI thread by the desktop shell in CARD-10.
- `rustls` adds a modest one-time compile cost (cached by Cargo thereafter).
