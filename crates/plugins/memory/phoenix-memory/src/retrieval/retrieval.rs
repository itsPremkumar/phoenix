use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};

use crate::service::{cosine, Embedder, MemoryItem, MemoryService};
use crate::types::MemoryType;

const RRF_K: f64 = 60.0;

#[derive(Debug, Clone)]
pub struct HybridHit {
    pub item: MemoryItem,
    pub score: f64,
    pub lexical_rank: Option<usize>,
    pub vector_rank: Option<usize>,
    pub fusion: f64,
}

#[derive(Debug, Clone)]
pub struct RetrievalOptions {
    pub limit: usize,
    pub types: Vec<MemoryType>,
    pub candidate_limit: usize,
    pub lexical_weight: f64,
    pub vector_weight: f64,
    pub signal_weight: f64,
    pub min_score: f64,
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
    pub fn for_types(types: Vec<MemoryType>) -> Self {
        RetrievalOptions {
            types,
            ..RetrievalOptions::default()
        }
    }

    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit.clamp(1, 100);
        self
    }
}

#[async_trait]
pub trait Reranker: Send + Sync {
    async fn rerank(&self, query: &str, hits: Vec<HybridHit>) -> Result<Vec<HybridHit>>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoReranker;

#[async_trait]
impl Reranker for NoReranker {
    async fn rerank(&self, _query: &str, hits: Vec<HybridHit>) -> Result<Vec<HybridHit>> {
        Ok(hits)
    }
}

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

#[derive(Debug, Clone)]
pub struct HashingEmbedder {
    embedding: phoenix_storage_surrealdb::support::HashingEmbedding,
}

impl HashingEmbedder {
    pub const DEFAULT_DIMENSIONS: usize =
        phoenix_storage_surrealdb::support::HashingEmbedding::DEFAULT_DIMENSIONS;

    pub fn new(dimensions: usize) -> Self {
        HashingEmbedder {
            embedding: phoenix_storage_surrealdb::support::HashingEmbedding::new(dimensions),
        }
    }

    pub fn model_name(&self) -> &str {
        self.embedding.model_name()
    }

    pub fn dimensions(&self) -> usize {
        self.embedding.dimensions()
    }
}

impl Default for HashingEmbedder {
    fn default() -> Self {
        HashingEmbedder::new(HashingEmbedder::DEFAULT_DIMENSIONS)
    }
}

#[async_trait]
impl Embedder for HashingEmbedder {
    fn is_local_computation(&self) -> bool {
        true
    }
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        Ok(self.embed_sync(text))
    }
}

impl HashingEmbedder {
    pub fn embed_sync(&self, text: &str) -> Vec<f32> {
        self.embedding.embed_sync(text)
    }
}

pub fn embedder_for(config: &phoenix_config::Config) -> std::sync::Arc<dyn Embedder> {
    match phoenix_models::embeddings::embedder_from_config(config) {
        Ok(Some(embedder)) => std::sync::Arc::from(embedder),
        Ok(None) => {
            if config.memory.local_embedder {
                tracing::warn!(
                    "no local/remote embedding model configured; falling back to HashingEmbedder (semantic HNSW/DISKANN recall will use deterministic token hashing)"
                );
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

#[derive(Debug, Clone, Copy, Default)]
pub struct NullEmbedder;

#[async_trait]
impl Embedder for NullEmbedder {
    fn is_local_computation(&self) -> bool {
        true
    }
    async fn embed(&self, _text: &str) -> Result<Vec<f32>> {
        Ok(Vec::new())
    }

    fn model_name(&self) -> &str {
        "none"
    }
}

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

#[derive(Clone)]
pub struct HybridRetriever {
    service: MemoryService,
    embedder: Option<Arc<dyn Embedder>>,
    reranker: Option<Arc<dyn Reranker>>,
    reranker_id: Option<String>,
}

impl HybridRetriever {
    pub fn new(service: MemoryService) -> Self {
        let embedder = service.embedder();
        HybridRetriever {
            service,
            embedder,
            reranker: None,
            reranker_id: None,
        }
    }

    pub fn with_reranker(mut self, reranker: Arc<dyn Reranker>) -> Self {
        self.reranker = Some(reranker);
        self.reranker_id = None;
        self
    }

    pub fn with_named_reranker(
        mut self,
        id: impl Into<String>,
        reranker: Arc<dyn Reranker>,
    ) -> Self {
        self.reranker = Some(reranker);
        self.reranker_id = Some(id.into());
        self
    }

    pub fn reranker_id(&self) -> Option<&str> {
        self.reranker_id.as_deref()
    }

    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    pub fn bind_memory(&self, service: MemoryService) -> Self {
        Self {
            embedder: service.embedder(),
            service,
            reranker: self.reranker.clone(),
            reranker_id: self.reranker_id.clone(),
        }
    }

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
                        let item = crate::service::try_row_to_item(candidate.row).ok()?;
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

fn recency_score(updated_at: &str) -> f64 {
    let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(updated_at) else {
        return 0.0;
    };
    let age = chrono::Utc::now().signed_duration_since(timestamp.with_timezone(&chrono::Utc));
    let days = age.num_seconds().max(0) as f64 / 86_400.0;
    (1.0 / (1.0 + days / 2.0)).clamp(0.0, 1.0)
}
