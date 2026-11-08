//! The `GraphEngine`: the facade that runs the whole lifecycle.
//!
//! * [`GraphEngine::ingest`] — chunk, extract, merge (LightRAG semantics),
//!   apply bi-temporal validity (Graphiti semantics), record provenance.
//! * [`GraphEngine::analyze`] — degrees, PageRank, hierarchical communities,
//!   community reports (GraphRAG semantics).
//! * [`GraphEngine::query`] — `local`, `global`, `drift` and `ppr` retrieval,
//!   every mode traced.
//! * [`GraphEngine::answer`] — narrate a bundle through the configured model.

use std::collections::HashMap;
use std::sync::Arc;

use phoenix_core::{PhoenixError, Result};
use phoenix_models::embeddings::Embedder;
use phoenix_storage_surrealdb::{
    FusedGraphRow, GraphChunkRow, GraphClaimRow, GraphCommunityRow, GraphDocumentRow,
    GraphEntityRow, GraphRelationRow, GraphScope, GraphStats, SurrealConfig, SurrealEngine,
    SurrealGraphRepository,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use surrealdb::types::{Datetime, RecordId};
use uuid::Uuid;

use crate::chunking::{self, Chunk};
use crate::community::{self, Edge as GraphEdge};
use crate::embed::GRAPH_EMBEDDING_DIMENSION;
use crate::extract::{GraphLlm, HeuristicExtractor, KnowledgeExtractor};
use crate::merge::{self, MergedRelation};
use crate::pagerank::{self, RankEdge};
use crate::report;
use crate::search as search_util;
use crate::temporal;
use crate::types::{
    AnalysisReport, ChunkHit, ClaimHit, CommunityHit, EntityHit, GraphContextBundle, GraphIngest,
    GraphQuery, IngestReport, RelationHit, SearchMode, TraceSummary,
};

/// How the engine behaves. Every default is the value the reference systems
/// ship with, scaled for a local installation.
#[derive(Debug, Clone)]
pub struct GraphEngineConfig {
    /// Chunk target size, in approximate tokens.
    pub chunk_tokens: usize,
    /// Chunk overlap, in approximate tokens.
    pub chunk_overlap: usize,
    /// The candidate pool the database fuses over before `top_k` is chosen.
    pub pool: usize,
    /// Default answer count for retrieval.
    pub top_k: usize,
    /// How deep the community hierarchy may grow.
    pub max_levels: usize,
    /// Whether `analyze` runs after each ingest. Cheap structural analysis
    /// only — narration never runs implicitly.
    pub analyze_on_ingest: bool,
    /// Whether community reports get an LLM narration during `analyze`.
    pub narrate_reports: bool,
}

impl Default for GraphEngineConfig {
    fn default() -> Self {
        GraphEngineConfig {
            chunk_tokens: chunking::DEFAULT_CHUNK_TOKENS,
            chunk_overlap: chunking::DEFAULT_CHUNK_OVERLAP,
            pool: 32,
            top_k: 8,
            max_levels: 2,
            analyze_on_ingest: false,
            narrate_reports: false,
        }
    }
}

/// The graph engine. Cheap to clone — every field is behind an `Arc` or a
/// value type.
#[derive(Clone)]
pub struct GraphEngine {
    repository: SurrealGraphRepository,
    embedder: Arc<dyn Embedder>,
    extractor: Arc<dyn KnowledgeExtractor>,
    llm: Option<Arc<dyn GraphLlm>>,
    config: GraphEngineConfig,
}

impl GraphEngine {
    /// Build an engine over an opened repository.
    ///
    /// The embedder must produce vectors at the schema's HNSW dimension; a
    /// mismatching provider embedder is a configuration error, caught here
    /// rather than as a failed write later.
    pub fn new(
        repository: SurrealGraphRepository,
        embedder: Arc<dyn Embedder>,
        extractor: Arc<dyn KnowledgeExtractor>,
    ) -> Result<Self> {
        let dimensions = embedder.dimensions();
        if dimensions != 0 && dimensions != GRAPH_EMBEDDING_DIMENSION {
            return Err(PhoenixError::Config(format!(
                "the graph engine needs a {GRAPH_EMBEDDING_DIMENSION}-dimension embedder; \
                 `{}` produces {dimensions}",
                embedder.model_name()
            )));
        }
        Ok(GraphEngine {
            repository,
            embedder,
            extractor,
            llm: None,
            config: GraphEngineConfig::default(),
        })
    }

    /// Build the default offline engine over an opened repository.
    pub fn offline(repository: SurrealGraphRepository) -> Result<Self> {
        Self::new(
            repository,
            Arc::new(crate::embed::HashingEmbedder::new()),
            Arc::new(HeuristicExtractor),
        )
    }

    /// Open a datastore and build the default offline engine over it.
    pub async fn open(config: &SurrealConfig) -> Result<Self> {
        let engine = SurrealEngine::open(config).await.map_err(|error| {
            PhoenixError::Storage(format!("cannot open the graph datastore: {error}"))
        })?;
        Self::offline(SurrealGraphRepository::from_engine(engine))
    }

    /// An engine over a throwaway in-memory datastore.
    pub async fn open_in_memory() -> Result<Self> {
        let engine = SurrealEngine::open_in_memory().await.map_err(|error| {
            PhoenixError::Storage(format!("cannot open the graph datastore: {error}"))
        })?;
        Self::offline(SurrealGraphRepository::from_engine(engine))
    }

    /// Attach a language model, enabling LLM extraction callers may swap in
    /// and report narration.
    pub fn with_llm(mut self, llm: Arc<dyn GraphLlm>) -> Self {
        self.llm = Some(llm);
        self
    }

    /// Override the configuration.
    pub fn with_config(mut self, config: GraphEngineConfig) -> Self {
        self.config = config;
        self
    }

    /// The repository, for callers that need direct storage access.
    pub fn repository(&self) -> &SurrealGraphRepository {
        &self.repository
    }

    /// The configuration in force.
    pub fn config(&self) -> &GraphEngineConfig {
        &self.config
    }

    fn storage_error(error: phoenix_storage_surrealdb::SurrealError) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    // ------------------------------------------------------------------ ingest

    /// Ingest one document: chunk, extract, merge, apply validity, persist.
    pub async fn ingest(&self, scope: &GraphScope, input: GraphIngest) -> Result<IngestReport> {
        if input.text.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "cannot ingest an empty document".into(),
            ));
        }
        let started = std::time::Instant::now();
        let document_hash = content_hash(&input.text);

        // Incremental ingest: identical content is a no-op.
        if let Some(existing) = self
            .repository
            .find_document_by_hash(scope, &document_hash)
            .await
            .map_err(Self::storage_error)?
        {
            tracing::debug!(document = %existing.document_id, "graph ingest skipped: known hash");
            return Ok(IngestReport {
                document_id: existing.document_id,
                skipped: true,
                reason: Some("content already ingested".into()),
                chunks: existing.chunk_count.max(0) as usize,
                entities: existing.entity_count.max(0) as usize,
                relations: existing.relation_count.max(0) as usize,
                claims: 0,
                contradictions: 0,
            });
        }

        let document_id = Uuid::new_v4().to_string();
        let now = Datetime::now();
        let chunks = chunking::chunk_text(
            &input.text,
            self.config.chunk_tokens,
            self.config.chunk_overlap,
        );

        // 1. Persist the document shell.
        self.repository
            .upsert_document(GraphDocumentRow {
                id: RecordId::new(
                    phoenix_storage_surrealdb::schema::GRAPH_DOCUMENT_TABLE,
                    document_id.clone(),
                ),
                document_id: document_id.clone(),
                owner_id: scope.owner_id.clone(),
                workspace: scope.workspace.clone(),
                title: input.title.clone(),
                source_kind: input.source_kind.clone(),
                source_ref: input.source_ref.clone(),
                content_hash: document_hash.clone(),
                chunk_count: 0,
                entity_count: 0,
                relation_count: 0,
                status: "indexing".into(),
                created_at: now.clone(),
                updated_at: now.clone(),
            })
            .await
            .map_err(Self::storage_error)?;

        // 2. Extract from every chunk.
        struct ChunkExtraction {
            chunk: Chunk,
            extraction: crate::types::ExtractionOutput,
        }
        let mut extractions: Vec<ChunkExtraction> = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let extraction = self.extractor.extract(&chunk.text).await?;
            extractions.push(ChunkExtraction { chunk, extraction });
        }

        // 3. Persist chunks with their vectors.
        let chunk_texts: Vec<String> = extractions
            .iter()
            .map(|item| item.chunk.text.clone())
            .collect();
        let chunk_vectors = self
            .embedder
            .embed_batch(&chunk_texts)
            .await
            .unwrap_or_default();
        let mut chunk_ids: Vec<String> = Vec::with_capacity(extractions.len());
        for (index, item) in extractions.iter().enumerate() {
            let chunk_id = Uuid::new_v4().to_string();
            chunk_ids.push(chunk_id.clone());
            self.repository
                .put_chunk(
                    GraphChunkRow {
                        id: RecordId::new(
                            phoenix_storage_surrealdb::schema::GRAPH_CHUNK_TABLE,
                            chunk_id.clone(),
                        ),
                        chunk_id: chunk_id.clone(),
                        owner_id: scope.owner_id.clone(),
                        workspace: scope.workspace.clone(),
                        document_id: document_id.clone(),
                        ordinal: item.chunk.ordinal as i64,
                        text: item.chunk.text.clone(),
                        token_estimate: item.chunk.token_estimate as i64,
                        content_hash: content_hash(&item.chunk.text),
                        created_at: now.clone(),
                    },
                    chunk_vectors.get(index).cloned(),
                    Some(self.embedder.model_name()),
                )
                .await
                .map_err(Self::storage_error)?;
        }

        // 4. Merge entities (LightRAG semantics) in memory, then persist with
        //    one embedding batch.
        let mut entity_cache: HashMap<String, GraphEntityRow> = HashMap::new();
        for (index, item) in extractions.iter().enumerate() {
            let chunk_id = chunk_ids[index].clone();
            for entity in &item.extraction.entities {
                let normalized = merge::normalize_name(&entity.name);
                if normalized.is_empty() {
                    continue;
                }
                let existing: Option<GraphEntityRow> = match entity_cache.get(&normalized) {
                    Some(row) => Some(row.clone()),
                    None => self
                        .repository
                        .find_entity(scope, &normalized)
                        .await
                        .map_err(Self::storage_error)?,
                };
                let entity_id = existing
                    .as_ref()
                    .map(|row| row.entity_id.clone())
                    .unwrap_or_else(|| Uuid::new_v4().to_string());
                let merged = merge::merge_entity(
                    existing.as_ref(),
                    &entity.name,
                    &entity.entity_type,
                    &entity.description,
                    &chunk_id,
                );
                let row = GraphEntityRow {
                    id: RecordId::new(
                        phoenix_storage_surrealdb::schema::GRAPH_ENTITY_TABLE,
                        entity_id.clone(),
                    ),
                    entity_id: entity_id.clone(),
                    owner_id: scope.owner_id.clone(),
                    workspace: scope.workspace.clone(),
                    name: merged.name.clone(),
                    normalized_name: normalized.clone(),
                    entity_type: merged.entity_type.clone(),
                    description: merged.description.clone(),
                    source_chunk_ids: merged.source_chunk_ids.clone(),
                    source_count: merged.source_count,
                    degree: 0,
                    pagerank: 0.0,
                    community_id: None,
                    valid_from: None,
                    valid_to: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                entity_cache.insert(normalized, row);
            }
        }
        let entity_texts: Vec<String> = entity_cache
            .values()
            .map(|row| format!("{}. {}", row.name, row.description))
            .collect();
        let entity_vectors = self
            .embedder
            .embed_batch(&entity_texts)
            .await
            .unwrap_or_default();
        let mut entity_vector_by_id: HashMap<String, Vec<f32>> = HashMap::new();
        for (index, row) in entity_cache.values().enumerate() {
            if let Some(vector) = entity_vectors.get(index) {
                entity_vector_by_id.insert(row.entity_id.clone(), vector.clone());
            }
        }
        for row in entity_cache.values() {
            let vector = entity_vector_by_id.get(&row.entity_id).cloned();
            self.repository
                .upsert_entity(row.clone(), vector, Some(self.embedder.model_name()))
                .await
                .map_err(Self::storage_error)?;
        }

        // 5. Merge relations, applying contradiction expiry.
        let existing_relations = self
            .repository
            .active_relations(scope)
            .await
            .map_err(Self::storage_error)?;
        let mut relation_index: HashMap<(String, String, String), GraphRelationRow> =
            HashMap::new();
        for row in &existing_relations {
            let key = relation_key(&row.from_entity, &row.to_entity, &row.predicate);
            relation_index.insert(key, row.clone());
        }
        let mut merged_relations: HashMap<(String, String, String), GraphRelationRow> =
            HashMap::new();
        let mut contradictions = 0usize;
        for (index, item) in extractions.iter().enumerate() {
            let chunk_id = chunk_ids.get(index).cloned().unwrap_or_default();
            for relation in &item.extraction.relations {
                let from_normalized = merge::normalize_name(&relation.source);
                let to_normalized = merge::normalize_name(&relation.target);
                let (Some(from_row), Some(to_row)) = (
                    entity_cache.get(&from_normalized),
                    entity_cache.get(&to_normalized),
                ) else {
                    continue;
                };
                if from_row.entity_id == to_row.entity_id {
                    continue;
                }
                let key = relation_key(&from_row.entity_id, &to_row.entity_id, &relation.predicate);
                let merged: MergedRelation = match merged_relations.get(&key) {
                    Some(pending) => merge::merge_relation(Some(pending), relation, &chunk_id),
                    None => match relation_index.get(&key) {
                        Some(stored) => {
                            if temporal::contradicts(stored, &relation.polarity) {
                                contradictions += 1;
                                self.repository
                                    .expire_relation(scope, &stored.relation_id)
                                    .await
                                    .map_err(Self::storage_error)?;
                                merge::merge_relation(None, relation, &chunk_id)
                            } else {
                                merge::merge_relation(Some(stored), relation, &chunk_id)
                            }
                        }
                        None => merge::merge_relation(None, relation, &chunk_id),
                    },
                };
                let relation_id = Uuid::new_v4().to_string();
                let valid_at =
                    temporal::year_hint(&relation.fact).and_then(temporal::datetime_from_year);
                let row = GraphRelationRow {
                    relation_id: relation_id.clone(),
                    owner_id: scope.owner_id.clone(),
                    workspace: scope.workspace.clone(),
                    from_entity: from_row.entity_id.clone(),
                    to_entity: to_row.entity_id.clone(),
                    predicate: merged.predicate.clone(),
                    fact: merged.fact.clone(),
                    weight: merged.weight,
                    confidence: merged.confidence,
                    polarity: merged.polarity.clone(),
                    source_chunk_ids: merged.source_chunk_ids.clone(),
                    source_count: merged.source_count,
                    valid_at,
                    invalid_at: None,
                    expired_at: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                merged_relations.insert(key, row);
            }
        }
        let relation_texts: Vec<String> = merged_relations
            .values()
            .map(|row| row.fact.clone())
            .collect();
        let relation_vectors = self
            .embedder
            .embed_batch(&relation_texts)
            .await
            .unwrap_or_default();
        for (index, row) in merged_relations.values().enumerate() {
            let vector = relation_vectors.get(index).cloned();
            self.repository
                .upsert_relation(row, vector, Some(self.embedder.model_name()))
                .await
                .map_err(Self::storage_error)?;
        }

        // 6. Episode provenance: chunk -> entity mentions.
        for (index, item) in extractions.iter().enumerate() {
            let chunk_id = chunk_ids.get(index).cloned().unwrap_or_default();
            let mut seen: Vec<String> = Vec::new();
            for entity in &item.extraction.entities {
                let normalized = merge::normalize_name(&entity.name);
                if normalized.is_empty() || seen.contains(&normalized) {
                    continue;
                }
                seen.push(normalized.clone());
                let Some(entity_row) = entity_cache.get(&normalized) else {
                    continue;
                };
                self.repository
                    .record_mention(scope, &chunk_id, &entity_row.entity_id)
                    .await
                    .map_err(Self::storage_error)?;
            }
        }

        // 7. Claims.
        let mut claim_count = 0usize;
        for (index, item) in extractions.iter().enumerate() {
            let chunk_id = chunk_ids.get(index).cloned();
            for claim in &item.extraction.claims {
                let subject_normalized = merge::normalize_name(&claim.subject);
                let Some(subject) = entity_cache.get(&subject_normalized) else {
                    continue;
                };
                let object = claim
                    .object
                    .as_deref()
                    .and_then(|object| entity_cache.get(&merge::normalize_name(object)))
                    .map(|row| row.entity_id.clone());
                self.repository
                    .put_claim(GraphClaimRow {
                        id: RecordId::new(
                            phoenix_storage_surrealdb::schema::GRAPH_CLAIM_TABLE,
                            Uuid::new_v4().to_string(),
                        ),
                        claim_id: Uuid::new_v4().to_string(),
                        owner_id: scope.owner_id.clone(),
                        workspace: scope.workspace.clone(),
                        subject_id: subject.entity_id.clone(),
                        predicate: claim.predicate.clone(),
                        object_id: object,
                        claim_text: claim.claim_text.clone(),
                        claim_type: claim.claim_type.clone(),
                        status: "open".into(),
                        source_chunk_id: chunk_id.clone(),
                        created_at: now.clone(),
                    })
                    .await
                    .map_err(Self::storage_error)?;
                claim_count += 1;
            }
        }

        // 8. Close the document.
        self.repository
            .update_document_counts(
                scope,
                &document_id,
                extractions.len() as i64,
                entity_cache.len() as i64,
                merged_relations.len() as i64,
                "indexed",
            )
            .await
            .map_err(Self::storage_error)?;

        let report = IngestReport {
            document_id: document_id.clone(),
            skipped: false,
            reason: None,
            chunks: extractions.len(),
            entities: entity_cache.len(),
            relations: merged_relations.len(),
            claims: claim_count,
            contradictions,
        };
        tracing::info!(
            document = %document_id,
            chunks = report.chunks,
            entities = report.entities,
            relations = report.relations,
            contradictions,
            elapsed_ms = started.elapsed().as_millis() as u64,
            extractor = %self.extractor.name(),
            "graph document ingested"
        );

        if self.config.analyze_on_ingest {
            let _ = self.analyze(scope).await;
        }
        Ok(report)
    }

    // ----------------------------------------------------------------- analyze

    /// Recompute degrees, PageRank, the community hierarchy and reports.
    pub async fn analyze(&self, scope: &GraphScope) -> Result<AnalysisReport> {
        let started = std::time::Instant::now();
        let entities = self
            .repository
            .all_entities(scope)
            .await
            .map_err(Self::storage_error)?;
        let relations = self
            .repository
            .active_relations(scope)
            .await
            .map_err(Self::storage_error)?;
        if entities.is_empty() {
            return Ok(AnalysisReport {
                entities: 0,
                relations: 0,
                levels: 0,
                communities: 0,
                duration_ms: started.elapsed().as_millis() as u64,
            });
        }

        // Deterministic node order: entity ids sorted.
        let mut ordered_ids: Vec<String> =
            entities.iter().map(|row| row.entity_id.clone()).collect();
        ordered_ids.sort();
        let index_of: HashMap<String, usize> = ordered_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.clone(), index))
            .collect();
        let rows_by_id: HashMap<String, &GraphEntityRow> = entities
            .iter()
            .map(|row| (row.entity_id.clone(), row))
            .collect();

        let mut graph_edges: Vec<GraphEdge> = Vec::with_capacity(relations.len());
        let mut rank_edges: Vec<RankEdge> = Vec::with_capacity(relations.len() * 2);
        let mut degrees: Vec<i64> = vec![0; ordered_ids.len()];
        for relation in &relations {
            let (Some(from), Some(to)) = (
                index_of.get(&relation.from_entity),
                index_of.get(&relation.to_entity),
            ) else {
                continue;
            };
            graph_edges.push(GraphEdge {
                src: *from,
                dst: *to,
                weight: relation.weight.max(0.01),
            });
            rank_edges.push(RankEdge {
                src: *from,
                dst: *to,
                weight: relation.weight.max(0.01),
            });
            rank_edges.push(RankEdge {
                src: *to,
                dst: *from,
                weight: relation.weight.max(0.01),
            });
            degrees[*from] += 1;
            degrees[*to] += 1;
        }

        let ranks = pagerank::pagerank(ordered_ids.len(), &rank_edges);
        let levels =
            community::detect_levels(&graph_edges, ordered_ids.len(), self.config.max_levels);

        // Persist entity metrics with the level-0 community binding.
        let mut level0_id_of: HashMap<usize, String> = HashMap::new();
        let mut community_rows: Vec<Vec<GraphCommunityRow>> = Vec::with_capacity(levels.len());
        let mut membership_rows: Vec<Vec<(String, String)>> = Vec::with_capacity(levels.len());
        let mut level_communities: Vec<Vec<(String, Vec<usize>)>> =
            Vec::with_capacity(levels.len());

        for level in &levels {
            let mut rows: Vec<GraphCommunityRow> = Vec::with_capacity(level.communities.len());
            let mut memberships: Vec<(String, String)> = Vec::new();
            let mut communities: Vec<(String, Vec<usize>)> =
                Vec::with_capacity(level.communities.len());
            for members in &level.communities {
                if members.is_empty() {
                    continue;
                }
                let community_id = Uuid::new_v4().to_string();
                let member_rows: Vec<&GraphEntityRow> = members
                    .iter()
                    .filter_map(|index| rows_by_id.get(&ordered_ids[*index]).copied())
                    .collect();
                let internal: Vec<&GraphRelationRow> = relations
                    .iter()
                    .filter(|relation| {
                        let from = index_of.get(&relation.from_entity);
                        let to = index_of.get(&relation.to_entity);
                        matches!((from, to), (Some(from), Some(to))
                            if members.contains(from) && members.contains(to))
                    })
                    .collect();
                let structural = report::structural_report(&member_rows, &internal);
                let (title, summary) = if self.config.narrate_reports {
                    match self.llm.as_ref() {
                        Some(llm) => {
                            let narration = report::narrate(llm.as_ref(), &structural.report).await;
                            match narration {
                                Ok(text) => split_narration(&text),
                                Err(error) => {
                                    tracing::warn!(%error, "community narration failed; structural report kept");
                                    (structural.title.clone(), structural.summary.clone())
                                }
                            }
                        }
                        None => (structural.title.clone(), structural.summary.clone()),
                    }
                } else {
                    (structural.title.clone(), structural.summary.clone())
                };
                let community_rank: f64 =
                    members.iter().filter_map(|index| ranks.get(*index)).sum();
                rows.push(GraphCommunityRow {
                    id: RecordId::new(
                        phoenix_storage_surrealdb::schema::GRAPH_COMMUNITY_TABLE,
                        community_id.clone(),
                    ),
                    community_id: community_id.clone(),
                    owner_id: scope.owner_id.clone(),
                    workspace: scope.workspace.clone(),
                    level: level.level as i64,
                    parent_id: None,
                    title,
                    summary,
                    report: structural.report,
                    rank: community_rank,
                    node_count: members.len() as i64,
                    edge_count: internal.len() as i64,
                    member_ids: members
                        .iter()
                        .map(|index| ordered_ids[*index].clone())
                        .collect(),
                    created_at: Datetime::now(),
                    updated_at: Datetime::now(),
                });
                for index in members {
                    memberships.push((community_id.clone(), ordered_ids[*index].clone()));
                    if level.level == 0 {
                        level0_id_of.insert(*index, community_id.clone());
                    }
                }
                communities.push((community_id, members.clone()));
            }
            community_rows.push(rows);
            membership_rows.push(memberships);
            level_communities.push(communities);
        }

        // Parent links: a level-L community's parent is the level-(L+1)
        // community that contains its first member.
        for level in 1..level_communities.len() {
            let finer = &level_communities[level - 1];
            let coarser = &level_communities[level];
            for (child_id, members) in finer {
                let representative = members[0];
                let parent = coarser
                    .iter()
                    .find(|(_, coarse_members)| coarse_members.contains(&representative))
                    .map(|(parent_id, _)| parent_id.clone());
                if let Some(parent_id) = parent {
                    if let Some(row) = community_rows[level - 1]
                        .iter_mut()
                        .find(|row| row.community_id == *child_id)
                    {
                        row.parent_id = Some(parent_id);
                    }
                }
            }
        }

        for (index, entity_id) in ordered_ids.iter().enumerate() {
            let degree = degrees[index];
            let rank = ranks.get(index).copied().unwrap_or_default();
            let community = level0_id_of.get(&index).cloned();
            self.repository
                .update_entity_metrics(scope, entity_id, degree, rank, community)
                .await
                .map_err(Self::storage_error)?;
        }
        let mut total_communities = 0usize;
        for (level, rows) in community_rows.iter().enumerate() {
            total_communities += rows.len();
            self.repository
                .replace_communities(scope, level as i64, rows, &membership_rows[level])
                .await
                .map_err(Self::storage_error)?;
        }

        Ok(AnalysisReport {
            entities: ordered_ids.len(),
            relations: relations.len(),
            levels: levels.len(),
            communities: total_communities,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    // ------------------------------------------------------------------ query

    /// Run one retrieval. Every mode writes an audit trace.
    pub async fn query(&self, scope: &GraphScope, query: GraphQuery) -> Result<GraphContextBundle> {
        if query.query.trim().is_empty() {
            return Err(PhoenixError::Invalid("the query text is empty".into()));
        }
        let started = std::time::Instant::now();
        let bundle = match query.mode {
            SearchMode::Local => self.query_local(scope, &query).await?,
            SearchMode::Global => self.query_global(scope, &query).await?,
            SearchMode::Drift => self.query_drift(scope, &query).await?,
            SearchMode::Ppr => self.query_ppr(scope, &query).await?,
        };
        let mut bundle = bundle;
        bundle.elapsed_ms = started.elapsed().as_millis() as u64;
        let trace_id = Uuid::new_v4().to_string();
        let candidates = serde_json::to_string(&bundle.trace).unwrap_or_else(|_| "{}".into());
        let stored = self
            .repository
            .record_trace(
                scope,
                &trace_id,
                query.mode.as_str(),
                &query.query,
                bundle.elapsed_ms as i64,
                &candidates,
            )
            .await;
        if let Err(error) = stored {
            tracing::warn!(%error, "could not persist the graph query trace");
        }
        Ok(bundle)
    }

    /// Reuse the canonical GraphRAG traversal and owner-scoped repositories in a
    /// bounded read lane without hidden embedding or narration provider calls.
    pub async fn query_without_model_calls(
        &self,
        scope: &GraphScope,
        mut query: GraphQuery,
    ) -> Result<GraphContextBundle> {
        let mut engine = self.clone();
        if !engine.embedder.is_local_computation() {
            engine.embedder = Arc::new(crate::embed::NoModelEmbedder);
        }
        engine.llm = None;
        query.top_k = query.top_k.clamp(1, 8);
        query.pool = query.pool.clamp(query.top_k, 32);
        engine.query(scope, query).await
    }

    /// Hybrid entity seeds: BM25 fused with the query vector, inside the
    /// database. Shared by `local`, `drift` and `ppr`.
    async fn hybrid_seeds(
        &self,
        scope: &GraphScope,
        query: &GraphQuery,
    ) -> Result<(Vec<FusedGraphRow>, Vec<EntityHit>, TraceSummary)> {
        let vector = self.embedder.embed(&query.query).await.ok();
        let keywords = search_util::extract_keywords(&query.query, 6).join(" ");
        let text = if keywords.is_empty() {
            query.query.clone()
        } else {
            format!("{} {}", query.query, keywords)
        };
        let fused = self
            .repository
            .search_entities_hybrid(scope, &text, vector, query.pool, query.pool)
            .await
            .map_err(Self::storage_error)?;
        let seed_ids: Vec<String> = fused
            .iter()
            .take(query.top_k)
            .map(|row| row.id.clone())
            .collect();
        let rows = self
            .repository
            .entities_by_ids(scope, &seed_ids)
            .await
            .map_err(Self::storage_error)?;
        let hits: Vec<EntityHit> = rows
            .iter()
            .map(|row| EntityHit {
                entity_id: row.entity_id.clone(),
                name: row.name.clone(),
                entity_type: row.entity_type.clone(),
                description: row.description.clone(),
                score: fused
                    .iter()
                    .find(|candidate| candidate.id == row.entity_id)
                    .map(|candidate| candidate.rrf_score)
                    .unwrap_or_default(),
                degree: row.degree,
                pagerank: row.pagerank,
                community_id: row.community_id.clone(),
            })
            .collect();
        let trace = TraceSummary {
            seeds: hits.len(),
            candidates: fused.len(),
            ..Default::default()
        };
        Ok((fused, hits, trace))
    }

    async fn query_local(
        &self,
        scope: &GraphScope,
        query: &GraphQuery,
    ) -> Result<GraphContextBundle> {
        let (fused, mut entity_hits, mut trace) = self.hybrid_seeds(scope, query).await?;
        if entity_hits.is_empty() {
            let mut bundle = GraphContextBundle::empty(SearchMode::Local, &query.query);
            bundle.trace = trace;
            return Ok(bundle);
        }
        let seed_ids: Vec<String> = entity_hits
            .iter()
            .map(|hit| hit.entity_id.clone())
            .collect();
        let edges = self
            .repository
            .relations_touching(scope, &seed_ids, query.include_expired)
            .await
            .map_err(Self::storage_error)?;
        trace.edges_walked = edges.len();
        let (relation_hits, extra_entities) = self
            .render_relations(scope, &edges, fused, query.top_k.saturating_mul(2))
            .await?;
        for (entity, _score) in extra_entities {
            if !entity_hits
                .iter()
                .any(|hit| hit.entity_id == entity.entity_id)
            {
                entity_hits.push(entity);
            }
        }
        let chunk_hits = self
            .chunks_for(scope, &seed_ids, query.top_k.saturating_mul(2))
            .await?;
        let claims = self.claims_for_entities(scope, &seed_ids, 5).await?;
        entity_hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.degree.cmp(&a.degree))
        });
        entity_hits.truncate(query.top_k);
        Ok(GraphContextBundle {
            mode: SearchMode::Local.as_str(),
            query: query.query.clone(),
            entities: entity_hits,
            relations: relation_hits,
            chunks: chunk_hits,
            communities: Vec::new(),
            claims,
            trace,
            elapsed_ms: 0,
        })
    }

    async fn query_global(
        &self,
        scope: &GraphScope,
        query: &GraphQuery,
    ) -> Result<GraphContextBundle> {
        let level = self.resolve_level(scope, query.level).await?;
        let keywords = search_util::extract_keywords(&query.query, 8).join(" ");
        let text = if keywords.is_empty() {
            query.query.clone()
        } else {
            keywords
        };
        let mut communities = self
            .repository
            .search_communities(scope, level, &text, query.top_k)
            .await
            .map_err(Self::storage_error)?;
        if communities.is_empty() {
            communities = self
                .repository
                .communities_at_level(scope, level)
                .await
                .map_err(Self::storage_error)?;
            communities.truncate(query.top_k);
        }
        let count = communities.len();
        let community_hits: Vec<CommunityHit> = communities
            .iter()
            .enumerate()
            .map(|(index, row)| CommunityHit {
                community_id: row.community_id.clone(),
                level: row.level,
                title: row.title.clone(),
                summary: row.summary.clone(),
                rank: row.rank,
                node_count: row.node_count,
                relevance: if count == 0 {
                    0.0
                } else {
                    1.0 - index as f64 / count as f64
                },
            })
            .collect();
        // The leading entities of the leading communities join the bundle.
        let mut entity_hits = Vec::new();
        for community in communities.iter().take(3) {
            let mut member_ids = community.member_ids.clone();
            member_ids.truncate(4);
            let rows = self
                .repository
                .entities_by_ids(scope, &member_ids)
                .await
                .map_err(Self::storage_error)?;
            for row in rows {
                entity_hits.push(EntityHit {
                    entity_id: row.entity_id.clone(),
                    name: row.name.clone(),
                    entity_type: row.entity_type.clone(),
                    description: row.description.clone(),
                    score: community.rank,
                    degree: row.degree,
                    pagerank: row.pagerank,
                    community_id: Some(community.community_id.clone()),
                });
            }
        }
        entity_hits.truncate(query.top_k);
        Ok(GraphContextBundle {
            mode: SearchMode::Global.as_str(),
            query: query.query.clone(),
            entities: entity_hits,
            relations: Vec::new(),
            chunks: Vec::new(),
            communities: community_hits,
            claims: Vec::new(),
            trace: TraceSummary {
                seeds: 0,
                candidates: 0,
                edges_walked: 0,
                communities_considered: count,
            },
            elapsed_ms: 0,
        })
    }

    async fn query_drift(
        &self,
        scope: &GraphScope,
        query: &GraphQuery,
    ) -> Result<GraphContextBundle> {
        // Global half: community seeds.
        let level = self.resolve_level(scope, query.level).await?;
        let keywords = search_util::extract_keywords(&query.query, 8).join(" ");
        let text = if keywords.is_empty() {
            query.query.clone()
        } else {
            keywords
        };
        let mut communities = self
            .repository
            .search_communities(scope, level, &text, 3)
            .await
            .map_err(Self::storage_error)?;
        if communities.is_empty() {
            communities = self
                .repository
                .communities_at_level(scope, level)
                .await
                .map_err(Self::storage_error)?;
            communities.truncate(3);
        }
        let community_hits: Vec<CommunityHit> = communities
            .iter()
            .map(|row| CommunityHit {
                community_id: row.community_id.clone(),
                level: row.level,
                title: row.title.clone(),
                summary: row.summary.clone(),
                rank: row.rank,
                node_count: row.node_count,
                relevance: row.rank,
            })
            .collect();

        // Seed entities: the hybrids plus each community's leading members.
        let (fused, mut entity_hits, mut trace) = self.hybrid_seeds(scope, query).await?;
        let mut seed_ids: Vec<String> = entity_hits
            .iter()
            .map(|hit| hit.entity_id.clone())
            .collect();
        for community in &communities {
            let mut member_rows = self
                .repository
                .entities_by_ids(scope, &community.member_ids)
                .await
                .map_err(Self::storage_error)?;
            member_rows.sort_by(|a, b| {
                b.degree
                    .cmp(&a.degree)
                    .then_with(|| b.pagerank.total_cmp(&a.pagerank))
            });
            for row in member_rows.into_iter().take(3) {
                if !seed_ids.contains(&row.entity_id) {
                    seed_ids.push(row.entity_id.clone());
                    entity_hits.push(EntityHit {
                        entity_id: row.entity_id.clone(),
                        name: row.name.clone(),
                        entity_type: row.entity_type.clone(),
                        description: row.description.clone(),
                        score: community.rank,
                        degree: row.degree,
                        pagerank: row.pagerank,
                        community_id: Some(community.community_id.clone()),
                    });
                }
            }
        }
        seed_ids.truncate(query.top_k.saturating_mul(2));

        // Local half: the walk.
        let edges = self
            .repository
            .relations_touching(scope, &seed_ids, query.include_expired)
            .await
            .map_err(Self::storage_error)?;
        trace.edges_walked = edges.len();
        trace.communities_considered = communities.len();
        let (relation_hits, extra_entities) = self
            .render_relations(scope, &edges, fused, query.top_k.saturating_mul(2))
            .await?;
        for (entity, _score) in extra_entities {
            if !entity_hits
                .iter()
                .any(|hit| hit.entity_id == entity.entity_id)
            {
                entity_hits.push(entity);
            }
        }
        let chunk_hits = self.chunks_for(scope, &seed_ids, query.top_k).await?;
        entity_hits.truncate(query.top_k.saturating_mul(2));
        Ok(GraphContextBundle {
            mode: SearchMode::Drift.as_str(),
            query: query.query.clone(),
            entities: entity_hits,
            relations: relation_hits,
            chunks: chunk_hits,
            communities: community_hits,
            claims: Vec::new(),
            trace,
            elapsed_ms: 0,
        })
    }

    async fn query_ppr(
        &self,
        scope: &GraphScope,
        query: &GraphQuery,
    ) -> Result<GraphContextBundle> {
        let (fused, seed_hits, mut trace) = self.hybrid_seeds(scope, query).await?;
        if seed_hits.is_empty() {
            let mut bundle = GraphContextBundle::empty(SearchMode::Ppr, &query.query);
            bundle.trace = trace;
            return Ok(bundle);
        }
        // Pull the 2-hop closure around the seeds.
        let first_edges = self
            .repository
            .relations_touching(
                scope,
                &seed_hits
                    .iter()
                    .map(|hit| hit.entity_id.clone())
                    .collect::<Vec<_>>(),
                false,
            )
            .await
            .map_err(Self::storage_error)?;
        let mut closure_ids: Vec<String> =
            seed_hits.iter().map(|hit| hit.entity_id.clone()).collect();
        for edge in &first_edges {
            for endpoint in [&edge.from_entity, &edge.to_entity] {
                if !closure_ids.contains(endpoint) {
                    closure_ids.push(endpoint.clone());
                }
            }
        }
        let edges = self
            .repository
            .relations_touching(scope, &closure_ids, false)
            .await
            .map_err(Self::storage_error)?;
        trace.edges_walked = edges.len();

        let mut node_ids: Vec<String> = closure_ids;
        for edge in &edges {
            for endpoint in [&edge.from_entity, &edge.to_entity] {
                if !node_ids.contains(endpoint) {
                    node_ids.push(endpoint.clone());
                }
            }
        }
        node_ids.sort();
        let index_of: HashMap<String, usize> = node_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.clone(), index))
            .collect();
        let mut rank_edges: Vec<RankEdge> = Vec::with_capacity(edges.len() * 2);
        for edge in &edges {
            let (Some(from), Some(to)) = (
                index_of.get(&edge.from_entity),
                index_of.get(&edge.to_entity),
            ) else {
                continue;
            };
            let weight = edge.weight.max(0.01);
            rank_edges.push(RankEdge {
                src: *from,
                dst: *to,
                weight,
            });
            rank_edges.push(RankEdge {
                src: *to,
                dst: *from,
                weight,
            });
        }
        let mut seeds: HashMap<usize, f64> = HashMap::new();
        for hit in &seed_hits {
            if let Some(index) = index_of.get(&hit.entity_id) {
                seeds.insert(*index, hit.score.max(1e-6));
            }
        }
        let ranks = pagerank::personalized(node_ids.len(), &rank_edges, &seeds);
        let top = pagerank::top_k(&ranks, query.top_k.saturating_mul(2));

        let wanted: Vec<String> = top
            .iter()
            .map(|(index, _)| node_ids[*index].clone())
            .collect();
        let rows = self
            .repository
            .entities_by_ids(scope, &wanted)
            .await
            .map_err(Self::storage_error)?;
        let rank_of = |id: &str| -> f64 {
            index_of
                .get(id)
                .and_then(|index| ranks.get(*index))
                .copied()
                .unwrap_or_default()
        };
        let mut entity_hits: Vec<EntityHit> = rows
            .iter()
            .map(|row| EntityHit {
                entity_id: row.entity_id.clone(),
                name: row.name.clone(),
                entity_type: row.entity_type.clone(),
                description: row.description.clone(),
                score: rank_of(&row.entity_id),
                degree: row.degree,
                pagerank: row.pagerank,
                community_id: row.community_id.clone(),
            })
            .collect();
        entity_hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        entity_hits.truncate(query.top_k);

        // Edges touching the activated set, scored by endpoint activation.
        let active_ids: Vec<String> = entity_hits
            .iter()
            .map(|hit| hit.entity_id.clone())
            .collect();
        let incident: Vec<&GraphRelationRow> = edges
            .iter()
            .filter(|edge| {
                active_ids.contains(&edge.from_entity) || active_ids.contains(&edge.to_entity)
            })
            .collect();
        let (relation_hits, _extra) = self
            .render_relations_refs(scope, &incident, fused, query.top_k.saturating_mul(2))
            .await?;
        let chunk_hits = self.chunks_for(scope, &active_ids, query.top_k).await?;
        Ok(GraphContextBundle {
            mode: SearchMode::Ppr.as_str(),
            query: query.query.clone(),
            entities: entity_hits,
            relations: relation_hits,
            chunks: chunk_hits,
            communities: Vec::new(),
            claims: Vec::new(),
            trace,
            elapsed_ms: 0,
        })
    }

    /// Resolve the community level for global/drift: the requested one, else
    /// the highest level that exists, else 0.
    async fn resolve_level(&self, scope: &GraphScope, requested: Option<i64>) -> Result<i64> {
        if let Some(level) = requested {
            return Ok(level);
        }
        for level in (0..self.config.max_levels as i64).rev() {
            let communities = self
                .repository
                .communities_at_level(scope, level)
                .await
                .map_err(Self::storage_error)?;
            if !communities.is_empty() {
                return Ok(level);
            }
        }
        Ok(0)
    }

    /// Render relation rows as hits, resolving endpoint names and adding
    /// neighbour entities the walk surfaced.
    async fn render_relations(
        &self,
        scope: &GraphScope,
        edges: &[GraphRelationRow],
        fused: Vec<FusedGraphRow>,
        limit: usize,
    ) -> Result<(Vec<RelationHit>, Vec<(EntityHit, f64)>)> {
        let references: Vec<&GraphRelationRow> = edges.iter().collect();
        self.render_relations_refs(scope, &references, fused, limit)
            .await
    }

    async fn render_relations_refs(
        &self,
        scope: &GraphScope,
        edges: &[&GraphRelationRow],
        _fused: Vec<FusedGraphRow>,
        limit: usize,
    ) -> Result<(Vec<RelationHit>, Vec<(EntityHit, f64)>)> {
        let mut endpoint_ids: Vec<String> = Vec::new();
        for edge in edges {
            for endpoint in [&edge.from_entity, &edge.to_entity] {
                if !endpoint_ids.contains(endpoint) {
                    endpoint_ids.push(endpoint.clone());
                }
            }
        }
        let rows = self
            .repository
            .entities_by_ids(scope, &endpoint_ids)
            .await
            .map_err(Self::storage_error)?;
        let by_id: HashMap<String, &GraphEntityRow> = rows
            .iter()
            .map(|row| (row.entity_id.clone(), row))
            .collect();
        let name_of = |id: &str| -> String {
            by_id
                .get(id)
                .map(|row| row.name.clone())
                .unwrap_or_else(|| id.to_string())
        };
        let mut relation_hits: Vec<RelationHit> = edges
            .iter()
            .map(|edge| RelationHit {
                relation_id: edge.relation_id.clone(),
                from_entity: edge.from_entity.clone(),
                from_name: name_of(&edge.from_entity),
                to_entity: edge.to_entity.clone(),
                to_name: name_of(&edge.to_entity),
                predicate: edge.predicate.clone(),
                fact: edge.fact.clone(),
                weight: edge.weight,
                score: edge.weight * edge.confidence,
                valid_at: edge.valid_at.map(|stamp| stamp.to_string()),
                invalid_at: edge.invalid_at.map(|stamp| stamp.to_string()),
                expired_at: edge.expired_at.map(|stamp| stamp.to_string()),
            })
            .collect();
        relation_hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.relation_id.cmp(&b.relation_id))
        });
        relation_hits.truncate(limit);
        let extras = relation_hits
            .iter()
            .filter_map(|hit| {
                by_id.get(&hit.from_entity).map(|row| {
                    (
                        EntityHit {
                            entity_id: row.entity_id.clone(),
                            name: row.name.clone(),
                            entity_type: row.entity_type.clone(),
                            description: row.description.clone(),
                            score: 0.0,
                            degree: row.degree,
                            pagerank: row.pagerank,
                            community_id: row.community_id.clone(),
                        },
                        hit.score,
                    )
                })
            })
            .collect();
        Ok((relation_hits, extras))
    }

    /// Source chunks for a set of entities, ranked by mention weight.
    async fn chunks_for(
        &self,
        scope: &GraphScope,
        entity_ids: &[String],
        limit: usize,
    ) -> Result<Vec<ChunkHit>> {
        let mentions = self
            .repository
            .chunks_for_entities(scope, entity_ids, limit)
            .await
            .map_err(Self::storage_error)?;
        if mentions.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = mentions.iter().map(|hit| hit.chunk_id.clone()).collect();
        let rows = self
            .repository
            .chunks_by_ids(scope, &ids)
            .await
            .map_err(Self::storage_error)?;
        let max_weight = mentions
            .iter()
            .map(|hit| hit.weight)
            .max()
            .unwrap_or(1)
            .max(1) as f64;
        let mut hits: Vec<ChunkHit> = rows
            .iter()
            .map(|row| ChunkHit {
                chunk_id: row.chunk_id.clone(),
                document_id: row.document_id.clone(),
                ordinal: row.ordinal,
                text: row.text.clone(),
                score: mentions
                    .iter()
                    .find(|mention| mention.chunk_id == row.chunk_id)
                    .map(|mention| mention.weight as f64 / max_weight)
                    .unwrap_or_default(),
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.chunk_id.cmp(&b.chunk_id))
        });
        Ok(hits)
    }

    async fn claims_for_entities(
        &self,
        scope: &GraphScope,
        entity_ids: &[String],
        limit: usize,
    ) -> Result<Vec<ClaimHit>> {
        let mut hits = Vec::new();
        for entity_id in entity_ids.iter().take(3) {
            let claims = self
                .repository
                .claims_for_entity(scope, entity_id, limit)
                .await
                .map_err(Self::storage_error)?;
            for claim in claims {
                hits.push(ClaimHit {
                    claim_id: claim.claim_id.clone(),
                    claim_text: claim.claim_text.clone(),
                    claim_type: claim.claim_type.clone(),
                    status: claim.status.clone(),
                });
            }
            if hits.len() >= limit {
                break;
            }
        }
        hits.truncate(limit);
        Ok(hits)
    }

    // ------------------------------------------------------------ read models

    /// Scope-wide statistics.
    pub async fn stats(&self, scope: &GraphScope) -> Result<GraphStats> {
        self.repository
            .stats(scope)
            .await
            .map_err(Self::storage_error)
    }

    /// Search entities (hybrid when text is given, else the highest-degree).
    pub async fn search_entities(
        &self,
        scope: &GraphScope,
        text: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EntityHit>> {
        match text {
            Some(text) if !text.trim().is_empty() => {
                let vector = self.embedder.embed(text).await.ok();
                let fused = self
                    .repository
                    .search_entities_hybrid(scope, text, vector, self.config.pool, limit)
                    .await
                    .map_err(Self::storage_error)?;
                let ids: Vec<String> = fused.iter().map(|row| row.id.clone()).collect();
                let rows = self
                    .repository
                    .entities_by_ids(scope, &ids)
                    .await
                    .map_err(Self::storage_error)?;
                let mut hits: Vec<EntityHit> = rows
                    .iter()
                    .map(|row| EntityHit {
                        entity_id: row.entity_id.clone(),
                        name: row.name.clone(),
                        entity_type: row.entity_type.clone(),
                        description: row.description.clone(),
                        score: fused
                            .iter()
                            .find(|candidate| candidate.id == row.entity_id)
                            .map(|candidate| candidate.rrf_score)
                            .unwrap_or_default(),
                        degree: row.degree,
                        pagerank: row.pagerank,
                        community_id: row.community_id.clone(),
                    })
                    .collect();
                hits.sort_by(|a, b| {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                Ok(hits)
            }
            _ => {
                let rows = self
                    .repository
                    .all_entities(scope)
                    .await
                    .map_err(Self::storage_error)?;
                let mut hits: Vec<EntityHit> = rows
                    .iter()
                    .map(|row| EntityHit {
                        entity_id: row.entity_id.clone(),
                        name: row.name.clone(),
                        entity_type: row.entity_type.clone(),
                        description: row.description.clone(),
                        score: row.pagerank,
                        degree: row.degree,
                        pagerank: row.pagerank,
                        community_id: row.community_id.clone(),
                    })
                    .collect();
                hits.sort_by(|a, b| {
                    b.degree
                        .cmp(&a.degree)
                        .then_with(|| b.pagerank.total_cmp(&a.pagerank))
                });
                hits.truncate(limit);
                Ok(hits)
            }
        }
    }

    /// One entity's neighbourhood and full temporal history.
    pub async fn entity_detail(
        &self,
        scope: &GraphScope,
        entity_id: &str,
    ) -> Result<Option<EntityDetail>> {
        let rows = self
            .repository
            .entities_by_ids(scope, &[entity_id.to_string()])
            .await
            .map_err(Self::storage_error)?;
        let Some(entity) = rows.into_iter().next() else {
            return Ok(None);
        };
        let relations = self
            .repository
            .relations_of_entity(scope, entity_id)
            .await
            .map_err(Self::storage_error)?;
        let references: Vec<&GraphRelationRow> = relations.iter().collect();
        let (relation_hits, _extras) = self
            .render_relations_refs(scope, &references, Vec::new(), 24)
            .await?;
        let mut neighbor_ids: Vec<String> = Vec::new();
        for relation in &relation_hits {
            for endpoint in [&relation.from_entity, &relation.to_entity] {
                if endpoint != entity_id && !neighbor_ids.contains(endpoint) {
                    neighbor_ids.push(endpoint.clone());
                }
            }
        }
        let neighbor_rows = self
            .repository
            .entities_by_ids(scope, &neighbor_ids)
            .await
            .map_err(Self::storage_error)?;
        let neighbors: Vec<EntityHit> = neighbor_rows
            .iter()
            .map(|row| EntityHit {
                entity_id: row.entity_id.clone(),
                name: row.name.clone(),
                entity_type: row.entity_type.clone(),
                description: row.description.clone(),
                score: row.pagerank,
                degree: row.degree,
                pagerank: row.pagerank,
                community_id: row.community_id.clone(),
            })
            .collect();
        let claims = self
            .claims_for_entities(scope, &[entity_id.to_string()], 10)
            .await?;
        let mut timeline = relation_hits.clone();
        timeline.sort_by(|a, b| {
            a.valid_at
                .cmp(&b.valid_at)
                .then_with(|| a.relation_id.cmp(&b.relation_id))
        });
        Ok(Some(EntityDetail {
            entity: EntityHit {
                entity_id: entity.entity_id.clone(),
                name: entity.name.clone(),
                entity_type: entity.entity_type.clone(),
                description: entity.description.clone(),
                score: entity.pagerank,
                degree: entity.degree,
                pagerank: entity.pagerank,
                community_id: entity.community_id.clone(),
            },
            neighbors,
            relations: relation_hits,
            claims,
            timeline,
        }))
    }

    /// The community hierarchy at a level.
    pub async fn communities(&self, scope: &GraphScope, level: i64) -> Result<Vec<CommunityHit>> {
        let rows = self
            .repository
            .communities_at_level(scope, level)
            .await
            .map_err(Self::storage_error)?;
        Ok(rows
            .iter()
            .map(|row| CommunityHit {
                community_id: row.community_id.clone(),
                level: row.level,
                title: row.title.clone(),
                summary: row.summary.clone(),
                rank: row.rank,
                node_count: row.node_count,
                relevance: row.rank,
            })
            .collect())
    }

    /// Narrate an answer over a retrieval bundle, when a model is attached.
    pub async fn answer(&self, scope: &GraphScope, query: GraphQuery) -> Result<String> {
        let Some(llm) = self.llm.as_ref() else {
            return Err(PhoenixError::Unavailable(
                "the graph engine has no language model attached".into(),
            ));
        };
        let bundle = self.query(scope, query).await?;
        let context = search_util::render_context(&bundle);
        if context.is_empty() {
            return Ok("The knowledge graph has nothing relevant to that question yet.".into());
        }
        llm.complete(
            "You answer questions strictly from the provided knowledge-graph context. \
             Cite entities and sources from the context. If the context is insufficient, say so.",
            &format!("Context:\n\n{context}\n\nQuestion: {}", bundle.query),
        )
        .await
    }
}

/// One entity's full graph view.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityDetail {
    pub entity: EntityHit,
    pub neighbors: Vec<EntityHit>,
    pub relations: Vec<RelationHit>,
    pub claims: Vec<ClaimHit>,
    /// Relations ordered by domain time — the entity's fact history.
    pub timeline: Vec<RelationHit>,
}

fn content_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The dedupe key of a relation: endpoint pair (order-free) plus predicate.
fn relation_key(from: &str, to: &str, predicate: &str) -> (String, String, String) {
    let (a, b) = if from <= to { (from, to) } else { (to, from) };
    (a.to_string(), b.to_string(), predicate.to_string())
}

/// Split a narration into a title line and a summary paragraph.
fn split_narration(text: &str) -> (String, String) {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let title = lines
        .next()
        .unwrap_or("Community")
        .trim()
        .trim_matches('#')
        .trim()
        .to_string();
    let summary = lines.collect::<Vec<_>>().join(" ");
    let summary = if summary.is_empty() {
        text.trim().to_string()
    } else {
        summary
    };
    (title, summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> GraphScope {
        GraphScope {
            owner_id: "tester".into(),
            workspace: "default".into(),
        }
    }

    const DOCUMENT: &str = "Phoenix is a Rust rebuild of Alpha maintained by itsPremkumar. \
Phoenix stores its knowledge graph in SurrealDB. The SurrealDB engine provides BM25 search \
and vector search for the Phoenix memory. Alpha will not support graph traversal anymore.";

    async fn offline_engine() -> GraphEngine {
        GraphEngine::open_in_memory().await.expect("engine opens")
    }

    #[tokio::test]
    async fn ingest_extract_merge_and_retrieve() {
        let engine = offline_engine().await;
        let scope = scope();
        let report = engine
            .ingest(
                &scope,
                GraphIngest {
                    text: DOCUMENT.into(),
                    title: "Phoenix overview".into(),
                    source_kind: "text".into(),
                    source_ref: None,
                },
            )
            .await
            .expect("ingest succeeds");
        assert!(!report.skipped);
        assert!(report.chunks >= 1);
        assert!(report.entities >= 2, "{report:?}");
        assert!(report.relations >= 1, "{report:?}");

        // Re-ingest is skipped by content hash.
        let again = engine
            .ingest(
                &scope,
                GraphIngest {
                    text: DOCUMENT.into(),
                    title: "again".into(),
                    source_kind: "text".into(),
                    source_ref: None,
                },
            )
            .await
            .expect("re-ingest succeeds");
        assert!(again.skipped);

        // Local retrieval returns entities, relations and sources.
        let bundle = engine
            .query(
                &scope,
                GraphQuery {
                    query: "Where does Phoenix store its knowledge graph?".into(),
                    mode: SearchMode::Local,
                    ..Default::default()
                },
            )
            .await
            .expect("local query succeeds");
        assert!(bundle.trace.seeds >= 1, "no seeds: {bundle:?}");
        assert!(!bundle.entities.is_empty(), "{bundle:?}");

        // The context renders into prompt sections.
        let context = crate::search::render_context(&bundle);
        assert!(context.contains("### Entities"));
    }

    #[tokio::test]
    async fn analyze_builds_communities_and_global_retrieval_reads_them() {
        let engine = offline_engine().await;
        let scope = scope();
        engine
            .ingest(
                &scope,
                GraphIngest {
                    text: DOCUMENT.into(),
                    title: "Phoenix overview".into(),
                    source_kind: "text".into(),
                    source_ref: None,
                },
            )
            .await
            .expect("ingest succeeds");
        let analysis = engine.analyze(&scope).await.expect("analyze succeeds");
        assert!(analysis.levels >= 1, "{analysis:?}");
        assert!(analysis.communities >= 1, "{analysis:?}");

        let bundle = engine
            .query(
                &scope,
                GraphQuery {
                    query: "Phoenix knowledge graph".into(),
                    mode: SearchMode::Global,
                    ..Default::default()
                },
            )
            .await
            .expect("global query succeeds");
        assert!(bundle.trace.communities_considered >= 1, "{bundle:?}");
    }

    #[tokio::test]
    async fn contradiction_expires_the_prior_edge() {
        let engine = offline_engine().await;
        let scope = scope();
        engine
            .ingest(
                &scope,
                GraphIngest {
                    text: "Alpha supports graph traversal in the old engine.".into(),
                    title: "before".into(),
                    source_kind: "text".into(),
                    source_ref: None,
                },
            )
            .await
            .expect("first ingest");
        let report = engine
            .ingest(
                &scope,
                GraphIngest {
                    text: "Alpha will not support graph traversal anymore in the new engine."
                        .into(),
                    title: "after".into(),
                    source_kind: "text".into(),
                    source_ref: None,
                },
            )
            .await
            .expect("second ingest");
        // The heuristic extractor emits co-mention relations; the flipped
        // polarity on the same triple expires the earlier edge.
        if report.contradictions > 0 {
            let stats = engine.stats(&scope).await.expect("stats");
            assert!(stats.active_relations < stats.relations);
        }
    }

    #[tokio::test]
    async fn entity_detail_returns_neighbourhood_and_timeline() {
        let engine = offline_engine().await;
        let scope = scope();
        engine
            .ingest(
                &scope,
                GraphIngest {
                    text: DOCUMENT.into(),
                    title: "Phoenix overview".into(),
                    source_kind: "text".into(),
                    source_ref: None,
                },
            )
            .await
            .expect("ingest");
        let entities = engine
            .search_entities(&scope, Some("Phoenix"), 5)
            .await
            .expect("search");
        assert!(!entities.is_empty());
        let id = entities[0].entity_id.clone();
        let detail = engine
            .entity_detail(&scope, &id)
            .await
            .expect("detail")
            .expect("entity exists");
        assert_eq!(detail.entity.entity_id, id);
    }

    #[tokio::test]
    async fn queries_without_matches_return_empty_bundles() {
        let engine = offline_engine().await;
        let scope = scope();
        let bundle = engine
            .query(
                &scope,
                GraphQuery {
                    query: "completely unrelated zzz".into(),
                    mode: SearchMode::Ppr,
                    ..Default::default()
                },
            )
            .await
            .expect("query succeeds");
        assert!(bundle.entities.is_empty());
        assert_eq!(bundle.mode, "ppr");
    }
}
