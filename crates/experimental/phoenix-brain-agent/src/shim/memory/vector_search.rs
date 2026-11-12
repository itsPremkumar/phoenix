//! Chunk-aware vector search over the memory store (#998).
//!
//! The upstream implementation joined `documents`, `content_vectors` and
//! `vectors_vec` in SQL over a read-only SQLite connection. The SurrealDB
//! port reads the same information from the denormalized
//! `brain_chunk_vector` table (see `shim::db::schema`): one scan, no join,
//! no separate read-only connection — the engine handle is cloneable and
//! concurrent reads never block the writers.
//!
//! Scoring: cosine similarity computed in Rust over the stored `array<f32>`
//! embeddings. There is no vector index on purpose (the embedder dimension
//! is configurable), so this is a bounded linear scan — the right trade at
//! memory-index scale (hundreds to low thousands of chunks), exactly as
//! before.

use std::collections::HashMap;

// The derive and the trait share this name; importing it once makes the
// derive resolve under edition 2024's stricter path rules.
use surrealdb::types::SurrealValue;

use crate::shim::db::BrainStore;
use crate::shim::db::store::{optional, value};

/// One matching chunk, identified by the document it belongs to.
#[derive(Debug, Clone)]
pub struct ChunkHit {
    pub collection: String,
    pub path: String,
    pub title: String,
    pub hash: String,
    /// Chunk index within the document.
    pub seq: usize,
    /// Character offset of the chunk in the document.
    pub pos: usize,
    /// Cosine similarity against the query.
    pub score: f32,
}

/// Placeholder model name written for content that could not be embedded.
///
/// Rows carrying it hold an empty vector, so they must never be scored: a
/// zero-length embedding would otherwise cosine to 0.0 and quietly occupy a
/// result slot.
const SKIPPED_MODEL: &str = "skipped-too-large";

/// One scanned row of `brain_chunk_vector`.
#[derive(SurrealValue)]
struct ChunkRow {
    collection: String,
    path: String,
    title: String,
    hash: String,
    seq: i64,
    pos: i64,
    embedding: Vec<f32>,
}

/// Cosine similarity between two f32 vectors. 0.0 on length mismatch or
/// zero norms (a degenerate vector must not score).
fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }

    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    dot / (norm_a * norm_b)
}

/// Best-scoring chunk per document, ranked, for `query_embedding`.
///
/// Returns at most `limit` documents. Deduplicating to the best chunk is
/// deliberate: a long document produces many chunks, and without this a single
/// verbose file would fill every result slot with its own near-duplicates and
/// crowd out other documents entirely.
///
/// `collection` scopes the search when set, which is what keeps separate bodies
/// of indexed content from bleeding into each other's results.
pub async fn search_chunks(
    store: &BrainStore,
    query_embedding: &[f32],
    limit: usize,
    collection: Option<&str>,
) -> Result<Vec<ChunkHit>, String> {
    if query_embedding.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

    // Bodies are deliberately not selected here. The scan touches every
    // embedded chunk, and joining document text onto it would pull the whole
    // corpus into memory to rank it.
    let mut response = store
        .db()
        .query(
            "SELECT collection, path, title, hash, seq, pos, embedding \
             FROM brain_chunk_vector \
             WHERE active = true AND model != $skipped \
               AND ($collection = NONE OR collection = $collection);",
        )
        .bind(("skipped", value(SKIPPED_MODEL.to_string())))
        .bind(("collection", optional(collection.map(str::to_string))))
        .await
        .map_err(|e| format!("Vector search query failed: {e}"))?
        .check()
        .map_err(|e| format!("Vector search query failed: {e}"))?;
    let rows: Vec<ChunkRow> = response
        .take(0)
        .map_err(|e| format!("Vector row decode failed: {e}"))?;

    // Keep only the strongest chunk per document as we go, so peak memory is
    // bounded by the document count rather than the chunk count.
    let mut best: HashMap<(String, String), ChunkHit> = HashMap::new();
    for row in rows {
        let embedding = row.embedding;
        if embedding.len() != query_embedding.len() {
            // A stored vector from a different embedding model. Comparing
            // across dimensions is meaningless, so skip rather than score it.
            continue;
        }

        let score = cosine_similarity(query_embedding, &embedding);
        let key = (row.collection.clone(), row.path.clone());
        let better = best.get(&key).is_none_or(|prev| score > prev.score);
        if better {
            best.insert(
                key,
                ChunkHit {
                    collection: row.collection,
                    path: row.path,
                    title: row.title,
                    hash: row.hash,
                    seq: row.seq as usize,
                    pos: row.pos as usize,
                    score,
                },
            );
        }
    }

    let mut hits: Vec<ChunkHit> = best.into_values().collect();
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            // Stable tie-break so repeated identical queries agree.
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.seq.cmp(&b.seq))
    });
    hits.truncate(limit);
    Ok(hits)
}
