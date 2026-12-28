# ADR 0005: Hybrid Search with FTS5, Pure-Rust Vectors, and RRF

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1 (`CARD-05` and downstream search/benchmarks)

## Context

Users expect to find any captured note, link, PDF, or OCR-extracted image using natural keywords or conceptual queries — even when an attachment has an arbitrary filename such as `scan_99381.pdf`. The search engine must:

1. Work offline with zero model server running (keyword-only fallback).
2. Surface both lexical matches (exact identifiers, dates, names) and semantic matches (conceptually similar text with zero word overlap).
3. Fuse results predictably without fragile score-normalization hacks.
4. Explain *why* each result matched via a concise snippet.
5. Add zero new dependencies or native C extensions that could complicate cross-platform builds.

## Decision

### 1. SQLite FTS5 Virtual Tables via Migration `0002_fts_search`

Add two FTS5 virtual tables kept in sync automatically by SQLite triggers and backfilled from existing rows during migration `0002`:

- `items_fts`: indexes `title`, `body`, and `source_url` (with `item_id UNINDEXED`).
- `chunks_fts`: indexes extracted attachment and item `content` (with `chunk_id UNINDEXED`, `item_id UNINDEXED`).

Using triggers keeps all existing `Store` CRUD and chunk-replacement paths automatically indexed with zero extra caller bookkeeping.

### 2. Pure-Rust Vector Similarity over SQLite BLOBs

Store embeddings in the existing `embeddings` table as raw little-endian `f32` byte arrays alongside `model` and `dim`. Compute cosine similarity directly in Rust over decoded `f32` slices.

- **Why not a native vector extension:** Avoids shipping or compiling extra C extensions across Linux, macOS, and Windows toolchains.
- **Performance trade-off:** Linear scan over stored vectors is simple, predictable, and well within the v0.0.1 latency budget at 10,000 items (measured directly in CARD-09). If future versions exceed that scale, an approximate index can be introduced behind the same `search` API.

### 3. Reciprocal Rank Fusion (RRF)

Combine ranked keyword results (SQLite FTS5 `bm25()`) and ranked semantic results (cosine similarity descending) using standard RRF with 1-based ranks and default `k = 60.0`:

```text
score(item) = sum_r (1.0 / (k + rank_r(item)))
```

Each item contributes at most once per signal (using its best-ranked hit across `items_fts`/`chunks_fts` for keyword, and its highest-similarity chunk for semantic). Ties break deterministically by `item_id ASC`.

### 4. Safe FTS5 Query Sanitization

Raw user queries frequently contain punctuation (`"`, `:`, `(`, `)`, `-`, `*`) that can trigger FTS5 syntax errors. The sanitizer extracts alphanumeric/Unicode tokens, discards standalone punctuation, double-quotes each token, and joins them safely so arbitrary user input never produces a SQLite query error. Empty sanitized queries return an empty result list immediately.

### 5. Match Explanation & Snippets

Every `SearchHit` reports `match_reason` (`Keyword`, `Semantic`, or `Hybrid`), optional 1-based `keyword_rank` and `semantic_rank`, and a human-readable `snippet` (matched FTS context for keyword/hybrid hits, or the best-matching chunk text for semantic hits).

### 6. Zero New Crates

All search functionality builds purely on Rust `std` and the already-bundled `rusqlite` FTS5 engine.

## Consequences

### Positive

- Zero new crates or native extension build risks.
- Full offline usability with keyword-only fallback when no embeddings exist.
- Attachment contents with arbitrary filenames are immediately searchable via `chunks_fts`.
- Predictable, explainable ranking via RRF and match snippets.

### Trade-offs

- Exact linear cosine scan scales linearly with embedded chunk count; CARD-09 will measure and verify latency against the 10k-item budget.
