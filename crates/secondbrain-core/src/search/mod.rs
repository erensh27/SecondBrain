//! Hybrid search combining SQLite FTS5 keyword search, pure-Rust cosine similarity,
//! and Reciprocal Rank Fusion (RRF).

use std::cmp::Ordering;
use std::collections::HashMap;

use rusqlite::params;

use crate::error::Result;
use crate::extract::{chunk_text, DEFAULT_CHUNK_MAX_CHARS, DEFAULT_CHUNK_OVERLAP_CHARS};
use crate::model::ModelClient;
use crate::store::Store;

/// Default Reciprocal Rank Fusion smoothing constant.
pub const DEFAULT_RRF_K: f64 = 60.0;

/// Default maximum number of hits returned by [`hybrid_search`].
pub const DEFAULT_SEARCH_LIMIT: usize = 20;

/// Explains which signal(s) produced a [`SearchHit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchReason {
    Keyword,
    Semantic,
    Hybrid,
}

/// Ranked search result returned by [`hybrid_search`].
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub item_id: String,
    pub title: String,
    pub category_id: Option<String>,
    pub score: f64,
    pub keyword_rank: Option<usize>,
    pub semantic_rank: Option<usize>,
    pub match_reason: MatchReason,
    pub snippet: String,
}

/// Tuning options for [`hybrid_search`].
#[derive(Debug, Clone, PartialEq)]
pub struct SearchOptions {
    pub limit: usize,
    pub rrf_k: f64,
    pub model: Option<String>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: DEFAULT_SEARCH_LIMIT,
            rrf_k: DEFAULT_RRF_K,
            model: None,
        }
    }
}

/// Outcome of generating and storing embeddings for a single item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbeddingIndexOutcome {
    Indexed { chunks: usize },
    Skipped,
    Unavailable { reason: String },
}

/// Sanitizes arbitrary user input into a safe FTS5 query string.
///
/// Extracts Unicode alphanumeric tokens, wraps each in double quotes, and joins with spaces.
/// Returns `None` if no searchable tokens remain.
pub fn sanitize_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

/// Computes cosine similarity between two equal-length non-empty `f32` slices.
///
/// Returns `None` for empty vectors, length mismatches, or zero/non-finite norms.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }

    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;

    for (&x, &y) in a.iter().zip(b.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }

    if norm_a == 0.0 || norm_b == 0.0 || !norm_a.is_finite() || !norm_b.is_finite() {
        return None;
    }

    Some((dot / (norm_a.sqrt() * norm_b.sqrt())) as f32)
}

/// Runs FTS5 keyword search across both `items_fts` and `chunks_fts`, returning
/// `(item_id, snippet)` deduplicated by `item_id` and ordered by BM25 relevance.
pub fn keyword_search(store: &Store, query: &str, limit: usize) -> Result<Vec<(String, String)>> {
    let Some(fts_query) = sanitize_fts_query(query) else {
        return Ok(Vec::new());
    };
    if limit == 0 {
        return Ok(Vec::new());
    }

    let fetch_limit = i64::try_from(limit.saturating_mul(4).max(20)).unwrap_or(i64::MAX);
    let mut best_by_item: HashMap<String, (f64, String)> = HashMap::new();

    {
        let mut stmt = store.conn().prepare(
            "SELECT item_id,
                    bm25(items_fts) AS rank,
                    snippet(items_fts, -1, '[', ']', '...', 16) AS snip
             FROM items_fts
             WHERE items_fts MATCH ?1
             ORDER BY rank ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts_query, fetch_limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (item_id, rank, snippet) = row?;
            let entry = best_by_item
                .entry(item_id)
                .or_insert_with(|| (rank, snippet.clone()));
            if rank < entry.0 {
                *entry = (rank, snippet);
            }
        }
    }

    {
        let mut stmt = store.conn().prepare(
            "SELECT item_id,
                    bm25(chunks_fts) AS rank,
                    snippet(chunks_fts, 2, '[', ']', '...', 16) AS snip
             FROM chunks_fts
             WHERE chunks_fts MATCH ?1
             ORDER BY rank ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts_query, fetch_limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (item_id, rank, snippet) = row?;
            let entry = best_by_item
                .entry(item_id)
                .or_insert_with(|| (rank, snippet.clone()));
            if rank < entry.0 {
                *entry = (rank, snippet);
            }
        }
    }

    let mut ranked: Vec<(String, f64, String)> = best_by_item
        .into_iter()
        .map(|(item_id, (rank, snippet))| (item_id, rank, snippet))
        .collect();
    ranked.sort_by(|a, b| {
        a.1.partial_cmp(&b.1)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    ranked.truncate(limit);

    Ok(ranked
        .into_iter()
        .map(|(item_id, _, snippet)| (item_id, snippet))
        .collect())
}

/// Scans stored chunk embeddings and ranks items by highest cosine similarity.
pub fn semantic_search(
    store: &Store,
    query_embedding: &[f32],
    model: Option<&str>,
    limit: usize,
) -> Result<Vec<(String, f32, String)>> {
    if query_embedding.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

    let stored = store.list_embeddings_with_chunks(model)?;
    let mut best_by_item: HashMap<String, (f32, String)> = HashMap::new();

    for entry in stored {
        let Some(sim) = cosine_similarity(query_embedding, &entry.vector) else {
            continue;
        };
        let snippet = truncate_snippet(&entry.content, 180);
        let best = best_by_item
            .entry(entry.item_id)
            .or_insert_with(|| (sim, snippet.clone()));
        if sim > best.0 {
            *best = (sim, snippet);
        }
    }

    let mut ranked: Vec<(String, f32, String)> = best_by_item
        .into_iter()
        .map(|(item_id, (sim, snippet))| (item_id, sim, snippet))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    ranked.truncate(limit);

    Ok(ranked)
}

/// Fuses FTS5 keyword search and optional vector semantic search using Reciprocal Rank Fusion.
pub fn hybrid_search(
    store: &Store,
    query: &str,
    query_embedding: Option<&[f32]>,
    options: &SearchOptions,
) -> Result<Vec<SearchHit>> {
    if options.limit == 0 {
        return Ok(Vec::new());
    }

    let candidate_limit = options.limit.saturating_mul(3).max(50);
    let keyword_hits = keyword_search(store, query, candidate_limit)?;
    let semantic_hits = match query_embedding {
        Some(vec) => semantic_search(store, vec, options.model.as_deref(), candidate_limit)?,
        None => Vec::new(),
    };

    struct Accumulator {
        score: f64,
        keyword_rank: Option<usize>,
        semantic_rank: Option<usize>,
        keyword_snippet: Option<String>,
        semantic_snippet: Option<String>,
    }

    let mut fused: HashMap<String, Accumulator> = HashMap::new();

    for (idx, (item_id, snippet)) in keyword_hits.into_iter().enumerate() {
        let rank = idx + 1;
        let entry = fused.entry(item_id).or_insert(Accumulator {
            score: 0.0,
            keyword_rank: None,
            semantic_rank: None,
            keyword_snippet: None,
            semantic_snippet: None,
        });
        entry.score += 1.0 / (options.rrf_k + rank as f64);
        entry.keyword_rank = Some(rank);
        entry.keyword_snippet = Some(snippet);
    }

    for (idx, (item_id, _sim, snippet)) in semantic_hits.into_iter().enumerate() {
        let rank = idx + 1;
        let entry = fused.entry(item_id).or_insert(Accumulator {
            score: 0.0,
            keyword_rank: None,
            semantic_rank: None,
            keyword_snippet: None,
            semantic_snippet: None,
        });
        entry.score += 1.0 / (options.rrf_k + rank as f64);
        entry.semantic_rank = Some(rank);
        entry.semantic_snippet = Some(snippet);
    }

    let mut hits = Vec::with_capacity(fused.len());
    for (item_id, acc) in fused {
        let Ok(item) = store.get_item(&item_id) else {
            continue;
        };
        let match_reason = match (acc.keyword_rank, acc.semantic_rank) {
            (Some(_), Some(_)) => MatchReason::Hybrid,
            (Some(_), None) => MatchReason::Keyword,
            (None, Some(_)) => MatchReason::Semantic,
            (None, None) => continue,
        };
        let snippet = acc
            .keyword_snippet
            .or(acc.semantic_snippet)
            .unwrap_or_default();

        hits.push(SearchHit {
            item_id,
            title: item.title,
            category_id: item.category_id,
            score: acc.score,
            keyword_rank: acc.keyword_rank,
            semantic_rank: acc.semantic_rank,
            match_reason,
            snippet,
        });
    }

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.item_id.cmp(&b.item_id))
    });
    hits.truncate(options.limit);

    Ok(hits)
}

/// Computes and persists embeddings for all chunks of `item_id`.
///
/// Falls back cleanly to [`EmbeddingIndexOutcome::Unavailable`] if the local model
/// endpoint is unreachable or returns a transport/model error.
pub fn index_item_embeddings(
    store: &Store,
    client: &ModelClient,
    item_id: &str,
) -> Result<EmbeddingIndexOutcome> {
    let item = store.get_item(item_id)?;
    let mut chunks = store.list_chunks_for_item(item_id)?;
    if chunks.is_empty() {
        let combined = format!("{}\n{}", item.title, item.body);
        let generated = chunk_text(
            &combined,
            DEFAULT_CHUNK_MAX_CHARS,
            DEFAULT_CHUNK_OVERLAP_CHARS,
        );
        if generated.is_empty() {
            return Ok(EmbeddingIndexOutcome::Skipped);
        }
        chunks = store.replace_item_chunks(item_id, &generated)?;
    }

    let texts: Vec<String> = chunks.iter().map(|c| c.content.clone()).collect();
    let vectors = match client.embed_texts(&texts) {
        Ok(vecs) => vecs,
        Err(err) => {
            return Ok(EmbeddingIndexOutcome::Unavailable {
                reason: err.to_string(),
            });
        }
    };

    let model_name = "default";
    for (chunk, vector) in chunks.iter().zip(vectors.iter()) {
        store.upsert_chunk_embedding(&chunk.id, model_name, vector)?;
    }

    Ok(EmbeddingIndexOutcome::Indexed {
        chunks: vectors.len(),
    })
}

fn truncate_snippet(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let prefix: String = collapsed.chars().take(max_chars).collect();
        format!("{prefix}...")
    }
}
