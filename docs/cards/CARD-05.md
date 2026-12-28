# CARD-05: Hybrid Search (FTS5 + Vector + Reciprocal Rank Fusion)

## Goal

Implement hybrid search combining SQLite FTS5 keyword search (over both items and extracted attachment chunks), pure-Rust cosine similarity over stored `f32` embedding vectors, and Reciprocal Rank Fusion (RRF) with safe query sanitization, match reasons, and human-readable snippets — with zero new crates.

## Checklist Mapping

- `ROADMAP.md` row **4 (search)**: Hybrid search (FTS5 + vector + RRF) (`CARD-05`).

## Concrete Behavior & API/Schema Contract

### 1. Migration `0002_fts_search` (`crates/secondbrain-core/src/store/migrations.rs`)

Append migration version `2`, name `"0002_fts_search"` to `SCHEMA_MIGRATIONS`:

- Virtual tables:
  - `items_fts` using `fts5(item_id UNINDEXED, title, body, source_url)`
  - `chunks_fts` using `fts5(chunk_id UNINDEXED, item_id UNINDEXED, content)`
- Backfill inside migration `0002`:
  - `INSERT INTO items_fts (item_id, title, body, source_url) SELECT id, title, body, COALESCE(source_url, '') FROM items;`
  - `INSERT INTO chunks_fts (chunk_id, item_id, content) SELECT id, item_id, content FROM chunks;`
- Sync triggers:
  - `items_fts_ai` (`AFTER INSERT ON items`)
  - `items_fts_ad` (`AFTER DELETE ON items`)
  - `items_fts_au` (`AFTER UPDATE ON items`)
  - `chunks_fts_ai` (`AFTER INSERT ON chunks`)
  - `chunks_fts_ad` (`AFTER DELETE ON chunks`)
  - `chunks_fts_au` (`AFTER UPDATE ON chunks`)

Update existing `store_opens_with_wal_and_foreign_keys` / `store_migrations_are_idempotent` tests only if they assert hardcoded `schema_version() == 1` (update to `2` / `schema_migrations` count `2`).

### 2. Embedding Storage Helpers (`crates/secondbrain-core/src/store/mod.rs`)

- Struct `StoredEmbedding` (`#[derive(Debug, Clone, PartialEq)]`):
  - `pub chunk_id: String`
  - `pub item_id: String`
  - `pub model: String`
  - `pub dim: usize`
  - `pub vector: Vec<f32>`
  - `pub content: String`
- Helpers:
  - `encode_f32_le(values: &[f32]) -> Vec<u8>` (public or module-level helper)
  - `decode_f32_le(bytes: &[u8]) -> Result<Vec<f32>>` (rejects byte lengths not divisible by 4)
- Methods on `Store`:
  - `upsert_chunk_embedding(&self, chunk_id: &str, model: &str, vector: &[f32]) -> Result<()>`
    - Rejects empty vectors (`dim == 0`).
    - Upserts on `chunk_id` conflict, storing `dim = vector.len() as i64` and little-endian `f32` bytes in `vector`.
  - `list_embeddings_with_chunks(&self, model: Option<&str>) -> Result<Vec<StoredEmbedding>>`
    - Joins `embeddings` with `chunks` (and optionally filters by `model`), decoding `vector` BLOBs into `Vec<f32>`.
  - `replace_item_chunks(&self, item_id: &str, chunks: &[String]) -> Result<Vec<Chunk>>`
    - Replaces item-level chunks where `attachment_id IS NULL` (useful for embedding item title/body when no attachments exist).

### 3. `search` Module (`crates/secondbrain-core/src/search/mod.rs`)

Export `pub mod search;` from `crates/secondbrain-core/src/lib.rs`:

- Constants:
  - `pub const DEFAULT_RRF_K: f64 = 60.0;`
  - `pub const DEFAULT_SEARCH_LIMIT: usize = 20;`
- Types:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum MatchReason`:
    - `Keyword`
    - `Semantic`
    - `Hybrid`
  - `#[derive(Debug, Clone, PartialEq)] pub struct SearchHit`:
    - `pub item_id: String`
    - `pub title: String`
    - `pub category_id: Option<String>`
    - `pub score: f64`
    - `pub keyword_rank: Option<usize>` (1-based)
    - `pub semantic_rank: Option<usize>` (1-based)
    - `pub match_reason: MatchReason`
    - `pub snippet: String`
  - `#[derive(Debug, Clone, PartialEq)] pub struct SearchOptions`:
    - `pub limit: usize` (default `DEFAULT_SEARCH_LIMIT`)
    - `pub rrf_k: f64` (default `DEFAULT_RRF_K`)
    - `pub model: Option<String>` (optional embedding model filter)
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum EmbeddingIndexOutcome`:
    - `Indexed { chunks: usize }`
    - `Skipped` (no non-empty text to embed)
    - `Unavailable { reason: String }`
- Functions:
  - `sanitize_fts_query(raw: &str) -> Option<String>`:
    - Splits on non-alphanumeric Unicode characters (preserving letters/digits across scripts).
    - Wraps each non-empty token in double quotes (`"token"`), joined with single spaces.
    - Returns `None` if zero tokens remain (e.g. `""`, `"   "`, `"---()"`).
  - `cosine_similarity(a: &[f32], b: &[f32]) -> Option<f32>`:
    - Returns `None` if `a.is_empty()`, `a.len() != b.len()`, or either vector has zero/non-finite norm.
    - Computes `dot(a, b) / (norm(a) * norm(b))`.
  - `keyword_search(store: &Store, query: &str, limit: usize) -> Result<Vec<(String, String)>>` (or internal typed struct returning `(item_id, snippet)` ordered by BM25):
    - Queries both `items_fts` and `chunks_fts` using the sanitized FTS5 query and `bm25(...)`.
    - Uses SQLite `snippet(...)` (or trimmed matched content) for the hit snippet.
    - Deduplicates by `item_id`, keeping the best-ranked match per item.
  - `semantic_search(store: &Store, query_embedding: &[f32], model: Option<&str>, limit: usize) -> Result<Vec<(String, f32, String)>>` (returning `(item_id, similarity, snippet)`):
    - Scans `store.list_embeddings_with_chunks(model)?`.
    - Computes `cosine_similarity`; keeps best chunk per `item_id`, sorts descending by similarity.
  - `hybrid_search(store: &Store, query: &str, query_embedding: Option<&[f32]>, options: &SearchOptions) -> Result<Vec<SearchHit>>`:
    - Runs `keyword_search` (always) and `semantic_search` (when `query_embedding` is `Some`).
    - Applies RRF: `score = sum(1.0 / (options.rrf_k + rank as f64))` using 1-based ranks.
    - Sets `match_reason` to `Hybrid` (both present), `Keyword`, or `Semantic`.
    - Uses keyword snippet for `Keyword`/`Hybrid` hits, and best-matching chunk content snippet for `Semantic` hits.
    - Sorts descending by `score`, then `item_id ASC` for deterministic tie-breaking, truncated to `options.limit`.
  - `index_item_embeddings(store: &Store, client: &ModelClient, item_id: &str) -> Result<EmbeddingIndexOutcome>`:
    - Loads the item and its existing chunks; if no chunks exist, chunks `format!("{}\n{}", item.title, item.body)` and saves via `replace_item_chunks`.
    - Calls `client.embed_texts(...)`; on transport/offline error or missing `embedding_model`, returns `Ok(EmbeddingIndexOutcome::Unavailable { reason })`.
    - Stores each returned vector via `store.upsert_chunk_embedding`.

## Edge Cases

1. Empty query `""`, whitespace-only `"   "`, or punctuation-only `"!@# () ---"` must return `Ok(vec![])` without SQLite errors.
2. Malformed FTS5 input such as `"unclosed \"quote"`, `"delhi: (march) -test"`, or `"OR NOT AND"` must never throw an FTS5 syntax error.
3. Attachment with random filename (e.g. `scan_99381.pdf`) whose extracted chunk contains `"train ticket delhi january"` must be found by keyword search for `"train ticket delhi january"`.
4. Updating or deleting an item or chunk must update/remove its FTS5 entries automatically via triggers.
5. Offline / no-embeddings mode (`query_embedding = None` or empty `embeddings` table) must cleanly return keyword hits with `MatchReason::Keyword` and `semantic_rank = None`.
6. Items with mismatched embedding dimensions or zero-norm vectors must be skipped safely without panicking or producing `NaN`.
7. Hybrid hit ranked in both keyword and semantic lists must receive the summed RRF score and outrank an item ranked at the same single rank in only one list.
8. `index_item_embeddings` against an unreachable endpoint must return `Ok(EmbeddingIndexOutcome::Unavailable { .. })` without breaking callers.

## Non-Goals

- No new crates added to `Cargo.toml` or `DEPENDENCIES.md`.
- No native `sqlite-vec` or external vector database.
- No structured booking-field query parser (CARD-06).
- No UI search palette (CARD-10).
- No 10k-item benchmark suite yet (CARD-09).

## Exact Automated Tests That Prove It

Integration tests in `crates/secondbrain-core/tests/search_integration.rs`:

1. `keyword_search_matches_title_and_body` — finds items matching title/body tokens and returns non-empty snippets containing the matched context.
2. `keyword_search_matches_attachment_chunk_with_random_filename` — inserts an item titled `"Upload"` with an attachment named `scan_99381.pdf` and extracted chunk `"train ticket delhi january"`; searching `"train ticket delhi january"` surfaces that item and snippet.
3. `fts_triggers_sync_on_update_and_delete` — updates an item's title (old term disappears, new term matches) and deletes it (no longer returned).
4. `semantic_search_surfaces_zero_lexical_overlap_hit` — stores orthogonal/similar `f32` vectors directly via `upsert_chunk_embedding`, searches with `query_embedding` and zero keyword overlap, verifies `MatchReason::Semantic`, `keyword_rank.is_none()`, `semantic_rank == Some(1)`, and snippet contains chunk text.
5. `hybrid_rrf_promotes_items_in_both_lists` — item A appears in both keyword and semantic lists, item B in keyword only, item C in semantic only; asserts item A ranks #1 with `MatchReason::Hybrid`, higher RRF score, and both ranks populated.
6. `offline_keyword_only_fallback_works` — with no embeddings stored and `query_embedding = None`, search returns keyword hits cleanly.
7. `query_sanitizer_handles_special_chars_and_empty` — tests `""`, `"   "`, `"unclosed \"quote"`, `"delhi: (march) -test"`, `"---()"` without panicking or returning SQLite errors.
8. `cosine_similarity_handles_mismatch_and_zero_norm` — verifies `None` on empty, length mismatch, and zero-norm vectors, and `1.0` / `0.0` on identical/orthogonal unit vectors.
9. `index_item_embeddings_handles_offline_gracefully` — verifies unreachable endpoint returns `Ok(EmbeddingIndexOutcome::Unavailable { .. })` without failing.

Verification commands:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] Migration `0002_fts_search` creates `items_fts` and `chunks_fts`, backfills existing rows, and keeps them synced via triggers.
- [ ] Pure-Rust `f32` LE encoding/decoding, `upsert_chunk_embedding`, `list_embeddings_with_chunks`, and `cosine_similarity` implemented.
- [ ] `search` module implements `sanitize_fts_query`, `keyword_search`, `semantic_search`, `hybrid_search` (RRF `k = 60.0`), `MatchReason`, snippets, and `index_item_embeddings`.
- [ ] Zero new crates added.
- [ ] All 9 new integration tests plus existing 36 tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
