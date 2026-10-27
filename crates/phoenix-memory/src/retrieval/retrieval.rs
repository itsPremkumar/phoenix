//! Hybrid retrieval: a lexical half, a semantic half, and a fused ranking.
//!
//! A keyword index alone fails on paraphrase ("how do I undo a commit" against "revert
//! the last change"). A vector index alone fails on rare identifiers, error codes and
//! file paths. Phoenix therefore retrieves from both and fuses the two rankings with
//! Reciprocal Rank Fusion, the same approach the production Rust memory systems use.
//!
//! The fusion is deliberate: RRF combines *rankings*, not scores, so a lexical score
//! and a cosine similarity — which are not comparable quantities — can be combined
//! without one silently dominating the other.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};

use crate::service::{cosine, Embedder, MemoryItem, MemoryService};
use crate::types::MemoryType;

/// The rank-fusion constant. Sixty is the value the original RRF paper settled on and
/// is what every production implementation uses.
const RRF_K: f64 = 60.0;

/// A candidate returned by hybrid retrieval.
#[derive(Debug, Clone)]
pub struct HybridHit {
    pub item: MemoryItem,
    /// The fused score. Larger is better.
    pub score: f64,
    /// The position of the record in the lexical ranking, if it appeared in it.
    pub lexical_rank: Option<usize>,
    /// The position of the record in the semantic ranking, if it appeared in it.
    pub vector_rank: Option<usize>,
    /// The reciprocal-rank-fusion score before it was normalized.
    pub fusion: f64,
}

/// How a recall should be performed.
#[derive(Debug, Clone)]
pub struct RetrievalOptions {
    /// The maximum number of hits to return.
    pub limit: usize,
    /// The memory types to search. Empty means "every type".
    pub types: Vec<MemoryType>,
    /// How many candidates each half of the retrieval may contribute.
    pub candidate_limit: usize,
    /// The weight of the lexical ranking in the fusion.
    pub lexical_weight: f64,
    /// The weight of the semantic ranking in the fusion.
    pub vector_weight: f64,
    /// The weight of the record's own signals (recency, importance, confidence).
    pub signal_weight: f64,
    /// Hits below this score are dropped.
    pub min_score: f64,
    /// Whether to walk the knowledge graph from the best hits.
    pub traverse_relations: bool,
}

impl Default for RetrievalOptions {
    fn default() -> Self {
        RetrievalOptions {
            limit: 8,
            types: Vec::new(),
            candidate_limit: 60,
            lexical_weight: 1.0,
            vector_weight: 1.0,
            signal_weight: 0.35,
            min_score: 0.0,
            traverse_relations: false,
        }
    }
}

impl RetrievalOptions {
    /// The options for one type.
    pub fn for_types(types: Vec<MemoryType>) -> Self {
        RetrievalOptions {
            types,
            ..RetrievalOptions::default()
        }
    }

    /// The options with a bounded number of results.
    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit.clamp(1, 100);
        self
    }
}

/// A pluggable reranker.
///
/// A reranker sees the fused ranking and may reorder it. It is the hook a model-based
/// reranker plugs into; the default keeps the fusion order.
#[async_trait]
pub trait Reranker: Send + Sync {
    /// Reorder the candidates for one query.
    async fn rerank(&self, query: &str, hits: Vec<HybridHit>) -> Result<Vec<HybridHit>>;
}

/// The reranker that keeps the fused order.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoReranker;

#[async_trait]
impl Reranker for NoReranker {
    async fn rerank(&self, _query: &str, hits: Vec<HybridHit>) -> Result<Vec<HybridHit>> {
        Ok(hits)
    }
}

/// A reranker that promotes the records the model is most likely to trust.
///
/// It is deliberately simple and deterministic: a record's own confidence and
/// uncertainty move it up or down, but they can never move it past a record that the
/// retrieval never found.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrustReranker;

#[async_trait]
impl Reranker for TrustReranker {
    async fn rerank(&self, _query: &str, mut hits: Vec<HybridHit>) -> Result<Vec<HybridHit>> {
        hits.sort_by(|a, b| {
            let trust = |hit: &HybridHit| hit.item.confidence - hit.item.uncertainty * 0.5;
            trust(b)
                .partial_cmp(&trust(a))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    b.fusion
                        .partial_cmp(&a.fusion)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        Ok(hits)
    }
}

/// A deterministic, local embedder.
///
/// Phoenix must be able to do semantic retrieval without an API key, a network round
/// trip or a GPU. This embedder hashes word and character features into a fixed-width
/// vector and normalizes it. It is not a language model: it captures lexical overlap
/// well and paraphrase poorly. It is the *default*, and a real embedder replaces it
/// when one is configured.
#[derive(Debug, Clone)]
pub struct HashingEmbedder {
    dimensions: usize,
    model_name: String,
}

impl HashingEmbedder {
    /// The default number of dimensions.
    pub const DEFAULT_DIMENSIONS: usize = 384;

    pub fn new(dimensions: usize) -> Self {
        HashingEmbedder {
            dimensions: dimensions.clamp(16, 4096),
            model_name: "hashing-v1".to_string(),
        }
    }

    /// The name recorded alongside a stored vector.
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// The number of dimensions.
    pub fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn hash(&self, token: &str) -> u64 {
        // FNV-1a: fast, well-distributed and stable across runs and platforms.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in token.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }
}

impl Default for HashingEmbedder {
    fn default() -> Self {
        HashingEmbedder::new(HashingEmbedder::DEFAULT_DIMENSIONS)
    }
}

#[async_trait]
impl Embedder for HashingEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        Ok(self.embed_sync(text))
    }
}

impl HashingEmbedder {
    /// The embedding, without the async wrapper.
    pub fn embed_sync(&self, text: &str) -> Vec<f32> {
        let mut vector = vec![0f32; self.dimensions];
        let lowered = text.to_lowercase();
        let mut tokens: Vec<String> = Vec::new();
        for token in lowered.split(|c: char| !c.is_alphanumeric()) {
            if token.chars().count() >= 2 {
                tokens.push(token.to_string());
            }
        }
        // Character trigrams give the vector some tolerance for morphology and typos.
        let mut features = tokens.clone();
        for token in &tokens {
            for chunk in token.as_bytes().chunks(3) {
                if chunk.len() == 3 {
                    features.push(String::from_utf8_lossy(chunk).to_string());
                }
            }
        }
        if features.is_empty() {
            return vector;
        }
        for token in &features {
            let hash = self.hash(token);
            let bucket = (hash % self.dimensions as u64) as usize;
            let sign = if (hash >> 63) & 1 == 1 { -1.0 } else { 1.0 };
            vector[bucket] += sign;
        }
        let norm: f32 = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        if norm > 0.0 {
            for value in vector.iter_mut() {
                *value /= norm;
            }
        }
        vector
    }
}

/// The embedder the configuration names.
///
/// A configured provider wins. The local embedder is the fallback, so hybrid
/// retrieval works with no configuration at all; and when the operator has turned
/// the local embedder off too, the service still runs with the lexical half alone.
pub fn embedder_for(config: &phoenix_config::Config) -> std::sync::Arc<dyn Embedder> {
    match phoenix_models::embeddings::embedder_from_config(config) {
        Ok(Some(embedder)) => std::sync::Arc::from(embedder),
        Ok(None) => {
            if config.memory.local_embedder {
                std::sync::Arc::new(HashingEmbedder::default())
            } else {
                std::sync::Arc::new(NullEmbedder)
            }
        }
        Err(error) => {
            tracing::warn!(
                %error,
                "the configured embedding provider could not be built; using the local embedder"
            );
            std::sync::Arc::new(HashingEmbedder::default())
        }
    }
}

/// An embedder that produces nothing, for a run with no vector index.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullEmbedder;

#[async_trait]
impl Embedder for NullEmbedder {
    async fn embed(&self, _text: &str) -> Result<Vec<f32>> {
        Ok(Vec::new())
    }

    fn model_name(&self) -> &str {
        "none"
    }
}

/// Builds the FTS5 match expression for a free-text query.
///
/// Every term is quoted, so a query can never be read as FTS5 syntax. A query with no
/// usable term yields `None` and the lexical half is simply skipped.
pub fn match_expression(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| term.chars().count() >= 2)
        .map(|term| term.to_lowercase())
        .take(16)
        .collect();
    if terms.is_empty() {
        return None;
    }
    Some(
        terms
            .iter()
            .map(|term| format!("\"{}\"", term.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

/// Retrieves memories from the lexical index, the vector store, or both.
#[derive(Clone)]
pub struct HybridRetriever {
    service: MemoryService,
    embedder: Option<Arc<dyn Embedder>>,
    reranker: Option<Arc<dyn Reranker>>,
    reranker_id: Option<String>,
}

impl HybridRetriever {
    /// Build a retriever over a memory service.
    pub fn new(service: MemoryService) -> Self {
        let embedder = service.embedder();
        HybridRetriever {
            service,
            embedder,
            reranker: None,
            reranker_id: None,
        }
    }

    /// Attach a reranker.
    pub fn with_reranker(mut self, reranker: Arc<dyn Reranker>) -> Self {
        self.reranker = Some(reranker);
        self.reranker_id = None;
        self
    }

    /// Attach a named plugin-provided reranker so diagnostics can identify the active
    /// strategy without exposing the concrete implementation type.
    pub fn with_named_reranker(
        mut self,
        id: impl Into<String>,
        reranker: Arc<dyn Reranker>,
    ) -> Self {
        self.reranker = Some(reranker);
        self.reranker_id = Some(id.into());
        self
    }

    /// Stable identity of the selected reranker contribution, if one is configured.
    pub fn reranker_id(&self) -> Option<&str> {
        self.reranker_id.as_deref()
    }

    /// The memory service behind the retriever.
    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    /// Rebind this retriever to a scoped memory service while retaining its selected
    /// reranker and deriving embeddings from the newly scoped service.
    pub fn bind_memory(&self, service: MemoryService) -> Self {
        Self {
            embedder: service.embedder(),
            service,
            reranker: self.reranker.clone(),
            reranker_id: self.reranker_id.clone(),
        }
    }

    /// Retrieve the memories that best answer a query.
    pub async fn retrieve(
        &self,
        query: &str,
        scope: Option<&str>,
        options: &RetrievalOptions,
    ) -> Result<Vec<HybridHit>> {
        if query.len() > 512 {
            return Err(PhoenixError::Invalid(
                "memory query exceeds 512 bytes".into(),
            ));
        }
        let limit = options.limit.clamp(1, 100);
        let candidate_limit = options.candidate_limit.clamp(limit, 400);
        let kinds: Vec<String> = options
            .types
            .iter()
            .map(|memory_type| memory_type.as_str().to_string())
            .collect();

        // A configured embedding provider is part of the requested retrieval path. If it
        // fails, report that failure instead of quietly degrading to lexical-only recall.
        let query_vector = match &self.embedder {
            Some(embedder) => Some(embedder.embed(query).await?),
            None => None,
        };
        let supports_native_rrf_weights = options.lexical_weight > 0.0
            && options.vector_weight > 0.0
            && (options.lexical_weight - options.vector_weight).abs() < f64::EPSILON;
        if self.service.store().has_native_memory_recall()
            && ((options.lexical_weight > 0.0
                && options.vector_weight > 0.0
                && !supports_native_rrf_weights)
                || (options.lexical_weight == 0.0 && options.vector_weight > 0.0))
        {
            return Err(PhoenixError::Unavailable(
                "this database's native rank fusion does not support the requested per-signal retrieval weights".into(),
            ));
        }
        if supports_native_rrf_weights {
            if let Some(native_hits) = self
                .service
                .store()
                .native_memory_recall(query, scope, query_vector.as_deref(), candidate_limit)
                .await?
            {
                let max_fusion = native_hits
                    .iter()
                    .map(|hit| hit.fusion)
                    .fold(0.0_f64, f64::max);
                let mut hits: Vec<HybridHit> = native_hits
                    .into_iter()
                    .filter_map(|candidate| {
                        let item = crate::service::row_to_item(candidate.row);
                        if !item.state.is_live()
                            || scope.is_some_and(|scope| item.scope != scope)
                            || !self.service.retrieval_enabled(item.memory_type)
                            || (!options.types.is_empty()
                                && !options.types.contains(&item.memory_type))
                        {
                            return None;
                        }
                        let signal = signal_score(&item, self.service.decay_enabled());
                        let normalized = if max_fusion > 0.0 {
                            candidate.fusion / max_fusion
                        } else {
                            0.0
                        };
                        let score = normalized * (1.0 - options.signal_weight.min(1.0))
                            + signal * options.signal_weight.min(1.0);
                        Some(HybridHit {
                            item,
                            score,
                            lexical_rank: candidate.lexical_rank,
                            vector_rank: candidate.vector_rank,
                            fusion: candidate.fusion,
                        })
                    })
                    .collect();
                hits.sort_by(|a, b| {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                hits.retain(|hit| hit.score >= options.min_score);
                hits.truncate(candidate_limit);
                return self.finish_hits(query, scope, options, hits).await;
            }
        }

        // ---- the lexical half ------------------------------------------------
        let mut lexical: Vec<(String, f64)> = Vec::new();
        if let Some(expression) = match_expression(query) {
            let hits = self
                .service
                .store()
                .search_memory_fts(&expression, scope, candidate_limit)
                .await?;
            lexical = hits
                .into_iter()
                .map(|hit| (hit.record_id, hit.score))
                .collect();
        }

        // ---- the semantic half -----------------------------------------------
        let mut vector: Vec<(String, f64)> = Vec::new();
        if let Some(query_vector) = &query_vector {
            let candidates = self
                .service
                .store()
                .list_memory_vectors(scope, &kinds, candidate_limit.max(50))
                .await?;
            let mut scored: Vec<(String, f64)> = candidates
                .into_iter()
                .filter_map(|candidate| {
                    if candidate.embedding.len() != query_vector.len() {
                        return None;
                    }
                    let similarity = cosine(&query_vector, &candidate.embedding).max(0.0);
                    Some((candidate.row.id, similarity))
                })
                .filter(|(_, similarity)| *similarity > 0.05)
                .collect();
            scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            scored.truncate(candidate_limit);
            vector = scored;
        }

        // ---- fuse ------------------------------------------------------------
        let mut fusion: HashMap<String, f64> = HashMap::new();
        let mut lexical_rank: HashMap<String, usize> = HashMap::new();
        let mut vector_rank: HashMap<String, usize> = HashMap::new();
        for (index, (id, _)) in lexical.iter().enumerate() {
            let rank = index + 1;
            if options.lexical_weight > 0.0 {
                lexical_rank.insert(id.clone(), rank);
            }
            *fusion.entry(id.clone()).or_insert(0.0) +=
                options.lexical_weight / (RRF_K + rank as f64);
        }
        for (index, (id, _)) in vector.iter().enumerate() {
            let rank = index + 1;
            if options.vector_weight > 0.0 {
                vector_rank.insert(id.clone(), rank);
            }
            *fusion.entry(id.clone()).or_insert(0.0) +=
                options.vector_weight / (RRF_K + rank as f64);
        }
        if fusion.is_empty() {
            return Ok(Vec::new());
        }

        // ---- load the records ------------------------------------------------
        let mut items: HashMap<String, MemoryItem> = HashMap::new();
        for id in fusion.keys() {
            if let Some(item) = self.service.get(id).await? {
                if !item.state.is_live() {
                    continue;
                }
                if !self.service.retrieval_enabled(item.memory_type) {
                    continue;
                }
                if let Some(scope) = scope {
                    if item.scope != scope {
                        continue;
                    }
                }
                if !options.types.is_empty() && !options.types.contains(&item.memory_type) {
                    continue;
                }
                items.insert(id.clone(), item);
            }
        }
        if items.is_empty() {
            return Ok(Vec::new());
        }

        let max_fusion = fusion
            .values()
            .copied()
            .fold(f64::MIN, f64::max)
            .max(f64::MIN_POSITIVE);
        let mut hits: Vec<HybridHit> = Vec::with_capacity(items.len());
        for (id, item) in items {
            let raw = fusion.get(&id).copied().unwrap_or(0.0);
            let normalized = if max_fusion > 0.0 {
                raw / max_fusion
            } else {
                0.0
            };
            let signal = signal_score(&item, self.service.decay_enabled());
            let score = normalized * (1.0 - options.signal_weight.min(1.0))
                + signal * options.signal_weight.min(1.0);
            hits.push(HybridHit {
                item,
                score,
                lexical_rank: lexical_rank.get(&id).copied(),
                vector_rank: vector_rank.get(&id).copied(),
                fusion: raw,
            });
        }
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.retain(|hit| hit.score >= options.min_score);
        hits.truncate(candidate_limit);

        self.finish_hits(query, scope, options, hits).await
    }

    async fn finish_hits(
        &self,
        query: &str,
        scope: Option<&str>,
        options: &RetrievalOptions,
        mut hits: Vec<HybridHit>,
    ) -> Result<Vec<HybridHit>> {
        if let Some(reranker) = &self.reranker {
            hits = reranker.rerank(query, hits).await?;
        }
        hits.truncate(options.limit.clamp(1, 100));

        // The recall is journalled so an operator can answer "what did the agent look
        // at, and what did it find".
        let tier_names: Vec<String> = hits
            .iter()
            .map(|hit| hit.item.memory_type.as_str().to_string())
            .collect();
        let hit_ids: Vec<String> = hits.iter().map(|hit| hit.item.id.clone()).collect();
        let journal_scope = scope.unwrap_or("workspace").to_string();
        if let Err(error) = self
            .service
            .store()
            .journal_recall(&journal_scope, query, &tier_names, &hit_ids)
            .await
        {
            tracing::warn!(%error, "memory recall succeeded but its trace could not be persisted");
        }

        // Retrieval is reinforcement: a record the agent keeps reaching for stays
        // sharp, and one it never touches is allowed to fade.
        for hit in &hits {
            if let Err(error) = self
                .service
                .store()
                .reinforce_memory_record(&hit.item.id)
                .await
            {
                tracing::warn!(memory_id = %hit.item.id, %error, "memory recall succeeded but reinforcement failed");
            }
        }

        Ok(hits)
    }
}

impl crate::MemoryServiceBinding for HybridRetriever {
    fn bind_memory(&self, service: MemoryService) -> Self {
        let mut bound = self.clone();
        bound.embedder = service.embedder();
        bound.service = service;
        bound
    }
}

/// The record's own relevance signals: how important it is, how confident the system
/// is, and how recently it was touched.
///
/// The signals are the *decayed* ones. A record nobody has touched for a month has
/// faded, and the retrieval must see it that way — otherwise a memory that was
/// written once and never used would outrank a memory the agent keeps reaching for.
fn signal_score(item: &MemoryItem, decay_enabled: bool) -> f64 {
    let importance = if decay_enabled {
        crate::decay::decayed_importance(item)
    } else {
        item.importance.clamp(0.0, 1.0)
    };
    let confidence = item.confidence.clamp(0.0, 1.0);
    let uncertainty = item.uncertainty.clamp(0.0, 1.0);
    let salience = if decay_enabled {
        crate::decay::decayed_salience(item)
    } else {
        item.salience.clamp(0.0, 1.0)
    };
    let recency = recency_score(item.updated_at.as_str());
    let base = importance * 0.3 + confidence * 0.25 + salience * 0.15 + recency * 0.3;
    (base * (1.0 - uncertainty * 0.5)).clamp(0.0, 1.0)
}

/// A recency score in `[0, 1]` that decays over roughly a week.
fn recency_score(updated_at: &str) -> f64 {
    let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(updated_at) else {
        return 0.0;
    };
    let age = chrono::Utc::now().signed_duration_since(timestamp.with_timezone(&chrono::Utc));
    let days = age.num_seconds().max(0) as f64 / 86_400.0;
    (1.0 / (1.0 + days / 2.0)).clamp(0.0, 1.0)
}
