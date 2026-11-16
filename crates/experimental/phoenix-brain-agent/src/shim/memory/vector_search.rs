use std::collections::HashMap;

use surrealdb::types::SurrealValue;

use crate::shim::db::BrainStore;
use crate::shim::db::store::{optional, value};

#[derive(Debug, Clone)]
pub struct ChunkHit {
    pub collection: String,
    pub path: String,
    pub title: String,
    pub hash: String,
    pub seq: usize,
    pub pos: usize,
    pub score: f32,
}

const SKIPPED_MODEL: &str = "skipped-too-large";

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

pub async fn search_chunks(
    store: &BrainStore,
    query_embedding: &[f32],
    limit: usize,
    collection: Option<&str>,
) -> Result<Vec<ChunkHit>, String> {
    if query_embedding.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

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

    let mut best: HashMap<(String, String), ChunkHit> = HashMap::new();
    for row in rows {
        let embedding = row.embedding;
        if embedding.len() != query_embedding.len() {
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
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.seq.cmp(&b.seq))
    });
    hits.truncate(limit);
    Ok(hits)
}
