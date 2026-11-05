//! Semantic Vector Memory & Embedding Index.
//!
//! Stores embedding vectors with metadata, supports cosine similarity calculation,
//! and retrieves top-K semantically relevant documents/snippets for cross-attention.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorRecord {
    pub id: String,
    pub text: String,
    pub embedding: Vec<f32>,
    pub metadata: HashMap<String, String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub id: String,
    pub text: String,
    pub score: f32,
    pub metadata: HashMap<String, String>,
}

pub struct VectorIndex {
    records: Vec<VectorRecord>,
}

impl Default for VectorIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl VectorIndex {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    pub fn insert(
        &mut self,
        id: impl Into<String>,
        text: impl Into<String>,
        embedding: Vec<f32>,
        metadata: HashMap<String, String>,
    ) {
        self.records.push(VectorRecord {
            id: id.into(),
            text: text.into(),
            embedding,
            metadata,
            created_at: Utc::now(),
        });
    }

    /// Cosine similarity between two float vectors.
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        if a.len() != b.len() || a.is_empty() {
            return 0.0;
        }

        let mut dot = 0.0f32;
        let mut norm_a = 0.0f32;
        let mut norm_b = 0.0f32;

        for (x, y) in a.iter().zip(b.iter()) {
            dot += x * y;
            norm_a += x * x;
            norm_b += y * y;
        }

        if norm_a <= 0.0 || norm_b <= 0.0 {
            0.0
        } else {
            dot / (norm_a.sqrt() * norm_b.sqrt())
        }
    }

    /// Finds top-K nearest records by cosine similarity with optional metadata filter.
    pub fn search(&self, query_embedding: &[f32], top_k: usize) -> Vec<SearchResult> {
        let mut scored: Vec<SearchResult> = self
            .records
            .iter()
            .map(|r| {
                let score = Self::cosine_similarity(query_embedding, &r.embedding);
                SearchResult {
                    id: r.id.clone(),
                    text: r.text.clone(),
                    score,
                    metadata: r.metadata.clone(),
                }
            })
            .collect();

        // Sort descending by score
        scored.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        scored.truncate(top_k);
        scored
    }

    pub fn count(&self) -> usize {
        self.records.len()
    }
}
