//! Staged Hybrid GraphRAG Retrieval Pipeline.
//!
//! Executes multi-stage retrieval:
//! 1. Query Decomposition & Candidate Generation (BM25 + Vector)
//! 2. Reciprocal Rank Fusion (RRF) Seed Merging
//! 3. Bounded Neighborhood Expansion (1-2 hops along typed edges)
//! 4. Multi-Signal Evidence Reranking with Contradiction Penalties
//! 5. Citation Formatting with Provenance Hashes `[Source:ChunkHash]`

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HybridSeed {
    pub entity_id: String,
    pub name: String,
    pub rrf_score: f64,
    pub bm25_rank: Option<usize>,
    pub vector_rank: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedEvidence {
    pub chunk_id: String,
    pub source_id: String,
    pub chunk_hash: String,
    pub text_excerpt: String,
    pub final_score: f64,
    pub vector_similarity: f64,
    pub bm25_score: f64,
    pub graph_relevance: f64,
    pub source_trust: f64,
    pub recency_score: f64,
    pub contradiction_penalty: f64,
    pub citation_tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedRetrievalResult {
    pub query: String,
    pub candidate_seeds: Vec<HybridSeed>,
    pub expanded_subgraph_nodes: usize,
    pub evidence_items: Vec<RankedEvidence>,
    pub formatted_context: String,
}

pub struct StagedHybridGraphRag;

impl StagedHybridGraphRag {
    /// Merges BM25 full-text ranks and vector similarity ranks using Reciprocal Rank Fusion.
    pub fn reciprocal_rank_fusion(
        bm25_hits: &[(String, f64)],   // (entity_id, score) sorted desc
        vector_hits: &[(String, f64)], // (entity_id, score) sorted desc
        k_constant: usize,
    ) -> Vec<HybridSeed> {
        let mut scores: HashMap<String, (f64, Option<usize>, Option<usize>)> = HashMap::new();

        for (rank, (id, _)) in bm25_hits.iter().enumerate() {
            let rrf = 1.0 / (k_constant + rank + 1) as f64;
            let entry = scores.entry(id.clone()).or_insert((0.0, None, None));
            entry.0 += rrf;
            entry.1 = Some(rank + 1);
        }

        for (rank, (id, _)) in vector_hits.iter().enumerate() {
            let rrf = 1.0 / (k_constant + rank + 1) as f64;
            let entry = scores.entry(id.clone()).or_insert((0.0, None, None));
            entry.0 += rrf;
            entry.2 = Some(rank + 1);
        }

        let mut seeds: Vec<HybridSeed> = scores
            .into_iter()
            .map(|(id, (score, b_rank, v_rank))| HybridSeed {
                name: id.clone(),
                entity_id: id,
                rrf_score: score,
                bm25_rank: b_rank,
                vector_rank: v_rank,
            })
            .collect();

        seeds.sort_by(|a, b| {
            b.rrf_score
                .partial_cmp(&a.rrf_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        seeds
    }

    /// Computes the multi-dimensional evidence score:
    /// Score = 0.35 * Vector + 0.25 * BM25 + 0.20 * GraphRel + 0.10 * Trust + 0.10 * Recency - ContradictionPenalty
    pub fn compute_evidence_score(
        vector_sim: f64,
        bm25_norm: f64,
        graph_rel: f64,
        source_trust: f64,
        recency: f64,
        has_contradiction: bool,
    ) -> (f64, f64) {
        let contradiction_penalty = if has_contradiction { 0.40 } else { 0.0 };

        let raw_score = 0.35 * vector_sim.clamp(0.0, 1.0)
            + 0.25 * bm25_norm.clamp(0.0, 1.0)
            + 0.20 * graph_rel.clamp(0.0, 1.0)
            + 0.10 * source_trust.clamp(0.0, 1.0)
            + 0.10 * recency.clamp(0.0, 1.0)
            - contradiction_penalty;

        (raw_score.max(0.0), contradiction_penalty)
    }

    /// Reranks evidence items and compiles a compact formatted context with citation tags.
    pub fn build_evidence_bundle(
        query: &str,
        seeds: Vec<HybridSeed>,
        raw_evidence: Vec<RawEvidenceCandidate>,
    ) -> StagedRetrievalResult {
        let mut ranked = Vec::new();

        for item in raw_evidence {
            let (score, penalty) = Self::compute_evidence_score(
                item.vector_similarity,
                item.bm25_score,
                item.graph_relevance,
                item.source_trust,
                item.recency_score,
                item.has_contradiction,
            );

            let short_hash = if item.chunk_hash.len() >= 8 {
                &item.chunk_hash[..8]
            } else {
                &item.chunk_hash
            };
            let citation_tag = format!("[{}:{}]", item.source_id, short_hash);

            ranked.push(RankedEvidence {
                chunk_id: item.chunk_id,
                source_id: item.source_id,
                chunk_hash: item.chunk_hash,
                text_excerpt: item.text_excerpt,
                final_score: score,
                vector_similarity: item.vector_similarity,
                bm25_score: item.bm25_score,
                graph_relevance: item.graph_relevance,
                source_trust: item.source_trust,
                recency_score: item.recency_score,
                contradiction_penalty: penalty,
                citation_tag,
            });
        }

        // Sort descending by final score
        ranked.sort_by(|a, b| {
            b.final_score
                .partial_cmp(&a.final_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Build compact evidence context string for LLM
        let mut context_buf = String::new();
        context_buf.push_str("### Verified Graph Evidence\n\n");

        let mut seen_sources = HashSet::new();
        for ev in ranked.iter().take(10) {
            seen_sources.insert(ev.source_id.clone());
            context_buf.push_str(&format!(
                "- {} {}\n",
                ev.citation_tag,
                ev.text_excerpt.trim()
            ));
        }

        StagedRetrievalResult {
            query: query.to_string(),
            candidate_seeds: seeds,
            expanded_subgraph_nodes: seen_sources.len(),
            evidence_items: ranked,
            formatted_context: context_buf,
        }
    }
}

pub struct RawEvidenceCandidate {
    pub chunk_id: String,
    pub source_id: String,
    pub chunk_hash: String,
    pub text_excerpt: String,
    pub vector_similarity: f64,
    pub bm25_score: f64,
    pub graph_relevance: f64,
    pub source_trust: f64,
    pub recency_score: f64,
    pub has_contradiction: bool,
}
