use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::schema::{
    GRAPH_CHUNK_TABLE, GRAPH_CHUNK_VECTOR_TABLE, GRAPH_CLAIM_TABLE, GRAPH_COMMUNITY_TABLE,
    GRAPH_DOCUMENT_TABLE, GRAPH_ENTITY_TABLE, GRAPH_ENTITY_VECTOR_TABLE, GRAPH_RELATION_TABLE,
    GRAPH_RELATION_VECTOR_TABLE,
};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GraphDocumentRow {
    pub id: RecordId,
    pub document_id: String,
    pub owner_id: String,
    pub workspace: String,
    pub title: String,
    pub source_kind: String,
    pub source_ref: Option<String>,
    pub content_hash: String,
    pub chunk_count: i64,
    pub entity_count: i64,
    pub relation_count: i64,
    pub status: String,
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GraphChunkRow {
    pub id: RecordId,
    pub chunk_id: String,
    pub owner_id: String,
    pub workspace: String,
    pub document_id: String,
    pub ordinal: i64,
    pub text: String,
    pub token_estimate: i64,
    pub content_hash: String,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GraphEntityRow {
    pub id: RecordId,
    pub entity_id: String,
    pub owner_id: String,
    pub workspace: String,
    pub name: String,
    pub normalized_name: String,
    pub entity_type: String,
    pub description: String,
    pub source_chunk_ids: Vec<String>,
    pub source_count: i64,
    pub degree: i64,
    pub pagerank: f64,
    pub community_id: Option<String>,
    pub valid_from: Option<Datetime>,
    pub valid_to: Option<Datetime>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GraphRelationRow {
    pub relation_id: String,
    pub owner_id: String,
    pub workspace: String,
    pub from_entity: String,
    pub to_entity: String,
    pub predicate: String,
    pub fact: String,
    pub weight: f64,
    pub confidence: f64,
    pub polarity: String,
    pub source_chunk_ids: Vec<String>,
    pub source_count: i64,
    pub valid_at: Option<Datetime>,
    pub invalid_at: Option<Datetime>,
    pub expired_at: Option<Datetime>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GraphClaimRow {
    pub id: RecordId,
    pub claim_id: String,
    pub owner_id: String,
    pub workspace: String,
    pub subject_id: String,
    pub predicate: String,
    pub object_id: Option<String>,
    pub claim_text: String,
    pub claim_type: String,
    pub status: String,
    pub source_chunk_id: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GraphCommunityRow {
    pub id: RecordId,
    pub community_id: String,
    pub owner_id: String,
    pub workspace: String,
    pub level: i64,
    pub parent_id: Option<String>,
    pub title: String,
    pub summary: String,
    pub report: String,
    pub rank: f64,
    pub node_count: i64,
    pub edge_count: i64,
    pub member_ids: Vec<String>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct FusedGraphRow {
    pub id: String,
    pub rrf_score: f64,
    pub bm25: Option<f64>,
    pub distance: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct GraphVectorRow {
    id: RecordId,
    chunk_id: Option<String>,
    entity_id: Option<String>,
    relation_id: Option<String>,
    owner_id: String,
    workspace: String,
    embedding: Vec<f64>,
    embedding_model: Option<String>,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MentionHitRow {
    pub chunk_id: String,
    pub weight: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CountRow {
    count: i64,
}

struct VectorTarget<'a> {
    table: &'static str,
    key_field: &'static str,
    key: &'a str,
    owner_id: &'a str,
    workspace: &'a str,
}

#[derive(Debug, Clone)]
pub struct GraphScope {
    pub owner_id: String,
    pub workspace: String,
}

#[derive(Clone)]
pub struct SurrealGraphRepository {
    engine: SurrealEngine,
}

impl SurrealGraphRepository {
    pub fn from_engine(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    pub async fn health(&self) -> SurrealResult<()> {
        self.engine.health_check().await
    }

    pub async fn upsert_document(&self, row: GraphDocumentRow) -> SurrealResult<()> {
        let id = row.id.clone();
        let _: Option<GraphDocumentRow> =
            self.engine
                .db()
                .upsert(id)
                .content(row)
                .await
                .map_err(|error| {
                    SurrealError::Query(format!("cannot upsert graph document: {error}"))
                })?;
        Ok(())
    }

    pub async fn documents(
        &self,
        scope: &GraphScope,
        limit: usize,
    ) -> SurrealResult<Vec<GraphDocumentRow>> {
        self.engine
            .query_with(
                "SELECT * FROM graph_document \
                 WHERE owner_id = $owner AND workspace = $ws \
                 ORDER BY updated_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn find_document_by_hash(
        &self,
        scope: &GraphScope,
        content_hash: &str,
    ) -> SurrealResult<Option<GraphDocumentRow>> {
        let rows: Vec<GraphDocumentRow> = self
            .engine
            .query_with(
                "SELECT * FROM graph_document \
                 WHERE owner_id = $owner AND workspace = $ws AND content_hash = $hash \
                 LIMIT 1;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("hash", value(content_hash.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn update_document_counts(
        &self,
        scope: &GraphScope,
        document_id: &str,
        chunks: i64,
        entities: i64,
        relations: i64,
        status: &str,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "UPDATE graph_document SET chunk_count = $chunks, entity_count = $entities, \
                 relation_count = $relations, status = $status, updated_at = time::now() \
                 WHERE owner_id = $owner AND workspace = $ws AND document_id = $id;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("id", value(document_id.to_string())),
                    ("chunks", value(chunks)),
                    ("entities", value(entities)),
                    ("relations", value(relations)),
                    ("status", value(status.to_string())),
                ],
            )
            .await
    }

    pub async fn put_chunk(
        &self,
        row: GraphChunkRow,
        embedding: Option<Vec<f32>>,
        embedding_model: Option<&str>,
    ) -> SurrealResult<()> {
        let id = row.id.clone();
        let (chunk_id, owner, workspace) = (
            row.chunk_id.clone(),
            row.owner_id.clone(),
            row.workspace.clone(),
        );
        self.upsert_with_vector(
            id,
            row,
            "graph chunk",
            VectorTarget {
                table: GRAPH_CHUNK_VECTOR_TABLE,
                key_field: "chunk_id",
                key: &chunk_id,
                owner_id: &owner,
                workspace: &workspace,
            },
            embedding,
            embedding_model,
        )
        .await
    }

    pub async fn chunks_by_ids(
        &self,
        scope: &GraphScope,
        ids: &[String],
    ) -> SurrealResult<Vec<GraphChunkRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.engine
            .query_with(
                "SELECT * FROM graph_chunk \
                 WHERE owner_id = $owner AND workspace = $ws AND chunk_id IN $ids;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("ids", value(ids.to_vec())),
                ],
            )
            .await
    }

    pub async fn chunks_for_document(
        &self,
        scope: &GraphScope,
        document_id: &str,
    ) -> SurrealResult<Vec<GraphChunkRow>> {
        self.engine
            .query_with(
                "SELECT * FROM graph_chunk \
                 WHERE owner_id = $owner AND workspace = $ws AND document_id = $doc \
                 ORDER BY ordinal;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("doc", value(document_id.to_string())),
                ],
            )
            .await
    }

    pub async fn upsert_entity(
        &self,
        row: GraphEntityRow,
        embedding: Option<Vec<f32>>,
        embedding_model: Option<&str>,
    ) -> SurrealResult<()> {
        let id = row.id.clone();
        let (entity_id, owner, workspace) = (
            row.entity_id.clone(),
            row.owner_id.clone(),
            row.workspace.clone(),
        );
        self.upsert_with_vector(
            id,
            row,
            "graph entity",
            VectorTarget {
                table: GRAPH_ENTITY_VECTOR_TABLE,
                key_field: "entity_id",
                key: &entity_id,
                owner_id: &owner,
                workspace: &workspace,
            },
            embedding,
            embedding_model,
        )
        .await
    }

    pub async fn find_entity(
        &self,
        scope: &GraphScope,
        normalized_name: &str,
    ) -> SurrealResult<Option<GraphEntityRow>> {
        let rows: Vec<GraphEntityRow> = self
            .engine
            .query_with(
                "SELECT * FROM graph_entity \
                 WHERE owner_id = $owner AND workspace = $ws AND normalized_name = $name \
                 LIMIT 1;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("name", value(normalized_name.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn entities_by_ids(
        &self,
        scope: &GraphScope,
        ids: &[String],
    ) -> SurrealResult<Vec<GraphEntityRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.engine
            .query_with(
                "SELECT * FROM graph_entity \
                 WHERE owner_id = $owner AND workspace = $ws AND entity_id IN $ids;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("ids", value(ids.to_vec())),
                ],
            )
            .await
    }

    pub async fn all_entities(&self, scope: &GraphScope) -> SurrealResult<Vec<GraphEntityRow>> {
        self.engine
            .query_with(
                "SELECT * FROM graph_entity \
                 WHERE owner_id = $owner AND workspace = $ws;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                ],
            )
            .await
    }

    pub async fn update_entity_metrics(
        &self,
        scope: &GraphScope,
        entity_id: &str,
        degree: i64,
        pagerank: f64,
        community_id: Option<String>,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "UPDATE graph_entity SET degree = $degree, pagerank = $rank, \
                 community_id = $community, updated_at = time::now() \
                 WHERE owner_id = $owner AND workspace = $ws AND entity_id = $id;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("id", value(entity_id.to_string())),
                    ("degree", value(degree)),
                    ("rank", value(pagerank)),
                    ("community", optional(community_id)),
                ],
            )
            .await
    }

    pub async fn search_entities_hybrid(
        &self,
        scope: &GraphScope,
        text: &str,
        vector: Option<Vec<f32>>,
        pool: usize,
        limit: usize,
    ) -> SurrealResult<Vec<FusedGraphRow>> {
        self.search_fused_hybrid(
            scope,
            text,
            vector,
            pool,
            limit,
            ENTITY_HYBRID_SEARCH,
            ENTITY_LEXICAL_SEARCH,
        )
        .await
    }

    pub async fn upsert_relation(
        &self,
        row: &GraphRelationRow,
        embedding: Option<Vec<f32>>,
        embedding_model: Option<&str>,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "RELATE OR UPDATE $from->$edge->$to SET \
                 relation_id = $rid, owner_id = $owner, workspace = $ws, \
                 predicate = $predicate, fact = $fact, weight = $weight, \
                 confidence = $confidence, polarity = $polarity, \
                 source_chunk_ids = $chunks, source_count = $count, \
                 valid_at = $valid_at, invalid_at = $invalid_at, expired_at = $expired_at, \
                 created_at = $created_at, updated_at = time::now();",
                vec![
                    (
                        "from",
                        value(RecordId::new(GRAPH_ENTITY_TABLE, row.from_entity.clone())),
                    ),
                    (
                        "edge",
                        value(RecordId::new(GRAPH_RELATION_TABLE, row.relation_id.clone())),
                    ),
                    (
                        "to",
                        value(RecordId::new(GRAPH_ENTITY_TABLE, row.to_entity.clone())),
                    ),
                    ("rid", value(row.relation_id.clone())),
                    ("owner", value(row.owner_id.clone())),
                    ("ws", value(row.workspace.clone())),
                    ("predicate", value(row.predicate.clone())),
                    ("fact", value(row.fact.clone())),
                    ("weight", value(row.weight)),
                    ("confidence", value(row.confidence)),
                    ("polarity", value(row.polarity.clone())),
                    ("chunks", value(row.source_chunk_ids.clone())),
                    ("count", value(row.source_count)),
                    ("valid_at", optional(row.valid_at)),
                    ("invalid_at", optional(row.invalid_at)),
                    ("expired_at", optional(row.expired_at)),
                    ("created_at", value(row.created_at)),
                ],
            )
            .await?;
        if let Some(vector) = embedding {
            self.put_vector(
                GRAPH_RELATION_VECTOR_TABLE,
                "relation_id",
                &row.relation_id,
                &row.owner_id,
                &row.workspace,
                vector,
                embedding_model,
            )
            .await?;
        }
        Ok(())
    }

    pub async fn active_relations(
        &self,
        scope: &GraphScope,
    ) -> SurrealResult<Vec<GraphRelationRow>> {
        self.relations_where(scope, "expired_at = NONE", &[]).await
    }

    pub async fn relations_touching(
        &self,
        scope: &GraphScope,
        entity_ids: &[String],
        include_expired: bool,
    ) -> SurrealResult<Vec<GraphRelationRow>> {
        if entity_ids.is_empty() {
            return Ok(Vec::new());
        }
        let records: Vec<RecordId> = entity_ids
            .iter()
            .map(|id| RecordId::new(GRAPH_ENTITY_TABLE, id.clone()))
            .collect();
        let filter = if include_expired {
            "(in IN $records OR out IN $records)"
        } else {
            "expired_at = NONE AND (in IN $records OR out IN $records)"
        };
        self.relations_where(scope, filter, &[("records", value(records))])
            .await
    }

    pub async fn relations_of_entity(
        &self,
        scope: &GraphScope,
        entity_id: &str,
    ) -> SurrealResult<Vec<GraphRelationRow>> {
        let record = RecordId::new(GRAPH_ENTITY_TABLE, entity_id.to_string());
        self.relations_where(
            scope,
            "in = $record OR out = $record",
            &[("record", value(record))],
        )
        .await
    }

    pub async fn expire_relation(
        &self,
        scope: &GraphScope,
        relation_id: &str,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "UPDATE graph_rel SET expired_at = time::now(), updated_at = time::now() \
                 WHERE owner_id = $owner AND workspace = $ws AND relation_id = $rid;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("rid", value(relation_id.to_string())),
                ],
            )
            .await
    }

    pub async fn search_relations_hybrid(
        &self,
        scope: &GraphScope,
        text: &str,
        vector: Option<Vec<f32>>,
        pool: usize,
        limit: usize,
    ) -> SurrealResult<Vec<FusedGraphRow>> {
        self.search_fused_hybrid(
            scope,
            text,
            vector,
            pool,
            limit,
            RELATION_HYBRID_SEARCH,
            RELATION_LEXICAL_SEARCH,
        )
        .await
    }

    pub async fn relations_by_ids(
        &self,
        scope: &GraphScope,
        ids: &[String],
    ) -> SurrealResult<Vec<GraphRelationRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.relations_where(
            scope,
            "relation_id IN $rids",
            &[("rids", value(ids.to_vec()))],
        )
        .await
    }

    pub async fn put_claim(&self, row: GraphClaimRow) -> SurrealResult<()> {
        let id = row.id.clone();
        let _: Option<GraphClaimRow> = self
            .engine
            .db()
            .upsert(id)
            .content(row)
            .await
            .map_err(|error| SurrealError::Query(format!("cannot upsert graph claim: {error}")))?;
        Ok(())
    }

    pub async fn claims_for_entity(
        &self,
        scope: &GraphScope,
        entity_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<GraphClaimRow>> {
        self.engine
            .query_with(
                "SELECT * FROM graph_claim \
                 WHERE owner_id = $owner AND workspace = $ws \
                 AND (subject_id = $id OR object_id = $id) \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("id", value(entity_id.to_string())),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn record_mention(
        &self,
        scope: &GraphScope,
        chunk_id: &str,
        entity_id: &str,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "RELATE $chunk->graph_mentions->$entity SET \
                 owner_id = $owner, workspace = $ws;",
                vec![
                    (
                        "chunk",
                        value(RecordId::new(GRAPH_CHUNK_TABLE, chunk_id.to_string())),
                    ),
                    (
                        "entity",
                        value(RecordId::new(GRAPH_ENTITY_TABLE, entity_id.to_string())),
                    ),
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                ],
            )
            .await
    }

    pub async fn chunks_for_entities(
        &self,
        scope: &GraphScope,
        entity_ids: &[String],
        limit: usize,
    ) -> SurrealResult<Vec<MentionHitRow>> {
        if entity_ids.is_empty() {
            return Ok(Vec::new());
        }
        let records: Vec<RecordId> = entity_ids
            .iter()
            .map(|id| RecordId::new(GRAPH_ENTITY_TABLE, id.clone()))
            .collect();
        #[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
        struct MentionRow {
            chunk_id: String,
        }
        let rows: Vec<MentionRow> = self
            .engine
            .query_with(
                "SELECT record::id(in) AS chunk_id FROM graph_mentions \
                 WHERE owner_id = $owner AND workspace = $ws AND out IN $records;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("records", value(records)),
                ],
            )
            .await?;
        let mut weights: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
        for row in rows {
            *weights.entry(row.chunk_id).or_default() += 1;
        }
        let mut hits: Vec<MentionHitRow> = weights
            .into_iter()
            .map(|(chunk_id, weight)| MentionHitRow { chunk_id, weight })
            .collect();
        hits.sort_by(|a, b| {
            b.weight
                .cmp(&a.weight)
                .then_with(|| a.chunk_id.cmp(&b.chunk_id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    pub async fn replace_communities(
        &self,
        scope: &GraphScope,
        level: i64,
        communities: &[GraphCommunityRow],
        memberships: &[(String, String)],
    ) -> SurrealResult<()> {
        self.engine
            .transaction(|tx| {
                let scope = scope.clone();
                let communities: Vec<GraphCommunityRow> = communities.to_vec();
                let memberships: Vec<(String, String)> = memberships.to_vec();
                Box::pin(async move {
                    const STEP: &str = "cannot replace graph communities";
                    tx.query("DELETE graph_member WHERE owner_id = $owner AND workspace = $ws AND level = $level;")
                        .bind(("owner", value(scope.owner_id.clone())))
                        .bind(("ws", value(scope.workspace.clone())))
                        .bind(("level", value(level)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?;
                    tx.query("DELETE graph_community WHERE owner_id = $owner AND workspace = $ws AND level = $level;")
                        .bind(("owner", value(scope.owner_id.clone())))
                        .bind(("ws", value(scope.workspace.clone())))
                        .bind(("level", value(level)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?;
                    for community in &communities {
                        tx.query("INSERT INTO graph_community $row;")
                            .bind(("row", value(community.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?;
                    }
                    for (community_id, entity_id) in &memberships {
                        tx.query("RELATE $community->graph_member->$entity SET owner_id = $owner, workspace = $ws, level = $level;")
                            .bind(("community", value(RecordId::new(GRAPH_COMMUNITY_TABLE, community_id.clone()))))
                            .bind(("entity", value(RecordId::new(GRAPH_ENTITY_TABLE, entity_id.clone()))))
                            .bind(("owner", value(scope.owner_id.clone())))
                            .bind(("ws", value(scope.workspace.clone())))
                            .bind(("level", value(level)))
                            .await
                            .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("{STEP}: {error}")))?;
                    }
                    Ok(())
                })
            })
            .await
    }

    pub async fn communities_at_level(
        &self,
        scope: &GraphScope,
        level: i64,
    ) -> SurrealResult<Vec<GraphCommunityRow>> {
        self.engine
            .query_with(
                "SELECT * FROM graph_community \
                 WHERE owner_id = $owner AND workspace = $ws AND level = $level \
                 ORDER BY node_count DESC;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("level", value(level)),
                ],
            )
            .await
    }

    pub async fn search_communities(
        &self,
        scope: &GraphScope,
        level: i64,
        text: &str,
        limit: usize,
    ) -> SurrealResult<Vec<GraphCommunityRow>> {
        self.engine
            .query_with(
                "SELECT * FROM graph_community \
                 WHERE owner_id = $owner AND workspace = $ws AND level = $level \
                 AND search_text @0@ $q \
                 ORDER BY search::score(0) DESC LIMIT $limit;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("level", value(level)),
                    ("q", value(text.to_string())),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn record_trace(
        &self,
        scope: &GraphScope,
        trace_id: &str,
        mode: &str,
        query: &str,
        duration_ms: i64,
        candidates: &str,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "CREATE graph_query_trace SET trace_id = $tid, owner_id = $owner, \
                 workspace = $ws, mode = $mode, query = $query, duration_ms = $duration, \
                 candidates = $candidates, created_at = time::now();",
                vec![
                    ("tid", value(trace_id.to_string())),
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("mode", value(mode.to_string())),
                    ("query", value(query.to_string())),
                    ("duration", value(duration_ms)),
                    ("candidates", value(candidates.to_string())),
                ],
            )
            .await
    }

    pub async fn stats(&self, scope: &GraphScope) -> SurrealResult<GraphStats> {
        let documents = self.count(scope, GRAPH_DOCUMENT_TABLE).await?;
        let chunks = self.count(scope, GRAPH_CHUNK_TABLE).await?;
        let entities = self.count(scope, GRAPH_ENTITY_TABLE).await?;
        let relations = self.count(scope, GRAPH_RELATION_TABLE).await?;
        let active = self
            .engine
            .query_with::<CountRow>(
                "SELECT count() AS count FROM graph_rel \
                 WHERE owner_id = $owner AND workspace = $ws AND expired_at = NONE;",
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                ],
            )
            .await?
            .first()
            .map(|row| row.count)
            .unwrap_or(0);
        let claims = self.count(scope, GRAPH_CLAIM_TABLE).await?;
        let communities = self.count(scope, GRAPH_COMMUNITY_TABLE).await?;
        Ok(GraphStats {
            documents,
            chunks,
            entities,
            relations,
            active_relations: active,
            claims,
            communities,
        })
    }

    async fn count(&self, scope: &GraphScope, table: &str) -> SurrealResult<i64> {
        let statement = format!(
            "SELECT count() AS count FROM {table} \
             WHERE owner_id = $owner AND workspace = $ws GROUP ALL;"
        );
        let rows: Vec<CountRow> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                ],
            )
            .await?;
        Ok(rows.first().map(|row| row.count).unwrap_or(0))
    }

    async fn upsert_with_vector<T>(
        &self,
        id: RecordId,
        row: T,
        entity_label: &'static str,
        vector_target: VectorTarget<'_>,
        embedding: Option<Vec<f32>>,
        embedding_model: Option<&str>,
    ) -> SurrealResult<()>
    where
        T: SurrealValue,
    {
        self.engine
            .db()
            .upsert::<Option<T>>(id)
            .content(row)
            .await
            .map_err(|error| {
                SurrealError::Query(format!("cannot upsert {entity_label}: {error}"))
            })?;
        if let Some(vector) = embedding {
            self.put_vector(
                vector_target.table,
                vector_target.key_field,
                vector_target.key,
                vector_target.owner_id,
                vector_target.workspace,
                vector,
                embedding_model,
            )
            .await?;
        }
        Ok(())
    }

    async fn search_fused_hybrid(
        &self,
        scope: &GraphScope,
        text: &str,
        vector: Option<Vec<f32>>,
        pool: usize,
        limit: usize,
        hybrid_statement: &'static str,
        lexical_statement: &'static str,
    ) -> SurrealResult<Vec<FusedGraphRow>> {
        let statement = if vector.is_some() {
            hybrid_statement
        } else {
            lexical_statement
        };
        let at = if vector.is_some() { 2 } else { 1 };
        let vector = match &vector {
            Some(vector) => {
                let values: Vec<f64> = vector.iter().map(|item| f64::from(*item)).collect();
                value(values)
            }
            None => surrealdb::types::Value::None,
        };
        let pool = i64::try_from(pool).unwrap_or(i64::MAX);
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.engine
            .query_with_at(
                statement,
                vec![
                    ("q", value(text.to_string())),
                    ("owner", value(scope.owner_id.clone())),
                    ("ws", value(scope.workspace.clone())),
                    ("pool", value(pool)),
                    ("limit", value(limit)),
                    ("v", vector),
                ],
                at,
            )
            .await
    }

    async fn put_vector(
        &self,
        table: &'static str,
        key_field: &'static str,
        key: &str,
        owner_id: &str,
        workspace: &str,
        vector: Vec<f32>,
        embedding_model: Option<&str>,
    ) -> SurrealResult<()> {
        let row = GraphVectorRow {
            id: RecordId::new(table, key.to_string()),
            chunk_id: (key_field == "chunk_id").then(|| key.to_string()),
            entity_id: (key_field == "entity_id").then(|| key.to_string()),
            relation_id: (key_field == "relation_id").then(|| key.to_string()),
            owner_id: owner_id.to_string(),
            workspace: workspace.to_string(),
            embedding: vector.iter().map(|item| *item as f64).collect(),
            embedding_model: embedding_model.map(str::to_string),
            updated_at: Datetime::now(),
        };
        let id = row.id.clone();
        let _: Option<GraphVectorRow> =
            self.engine
                .db()
                .upsert(id)
                .content(row)
                .await
                .map_err(|error| {
                    SurrealError::Query(format!("cannot upsert graph vector row: {error}"))
                })?;
        Ok(())
    }

    async fn relations_where(
        &self,
        scope: &GraphScope,
        filter: &str,
        extra: &[crate::engine::Param],
    ) -> SurrealResult<Vec<GraphRelationRow>> {
        let statement = format!(
            "SELECT relation_id, owner_id, workspace, record::id(in) AS from_entity, \
             record::id(out) AS to_entity, predicate, fact, weight, confidence, polarity, \
             source_chunk_ids, source_count, valid_at, invalid_at, expired_at, \
             created_at, updated_at \
             FROM graph_rel \
             WHERE owner_id = $owner AND workspace = $ws AND {filter};"
        );
        let mut params: Vec<crate::engine::Param> = vec![
            ("owner", value(scope.owner_id.clone())),
            ("ws", value(scope.workspace.clone())),
        ];
        params.extend_from_slice(extra);
        self.engine.query_with(&statement, params).await
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphStats {
    pub documents: i64,
    pub chunks: i64,
    pub entities: i64,
    pub relations: i64,
    pub active_relations: i64,
    pub claims: i64,
    pub communities: i64,
}

const ENTITY_LEXICAL_SEARCH: &str = r#"
LET $lex = (
    SELECT entity_id AS id, search::score(0) AS bm25
    FROM graph_entity
    WHERE owner_id = $owner AND workspace = $ws AND search_text @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
RETURN search::rrf([$lex], $limit, 60);
"#;

const ENTITY_HYBRID_SEARCH: &str = r#"
LET $lex = (
    SELECT entity_id AS id, search::score(0) AS bm25
    FROM graph_entity
    WHERE owner_id = $owner AND workspace = $ws AND search_text @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
LET $vec = (
    SELECT entity_id AS id, vector::distance::knn() AS distance
    FROM graph_entity_vec
    WHERE owner_id = $owner AND workspace = $ws AND embedding <|128,256|> $v
    ORDER BY distance
    LIMIT $pool
);
RETURN search::rrf([$lex, $vec], $limit, 60);
"#;

const RELATION_LEXICAL_SEARCH: &str = r#"
LET $lex = (
    SELECT relation_id AS id, search::score(0) AS bm25
    FROM graph_rel
    WHERE owner_id = $owner AND workspace = $ws AND fact @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
RETURN search::rrf([$lex], $limit, 60);
"#;

const RELATION_HYBRID_SEARCH: &str = r#"
LET $lex = (
    SELECT relation_id AS id, search::score(0) AS bm25
    FROM graph_rel
    WHERE owner_id = $owner AND workspace = $ws AND fact @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
LET $vec = (
    SELECT relation_id AS id, vector::distance::knn() AS distance
    FROM graph_rel_vec
    WHERE owner_id = $owner AND workspace = $ws AND embedding <|128,256|> $v
    ORDER BY distance
    LIMIT $pool
);
RETURN search::rrf([$lex, $vec], $limit, 60);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[tokio::test]
    async fn entities_and_relations_round_trip() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let repository = SurrealGraphRepository::from_engine(engine);
        let scope = GraphScope {
            owner_id: "tester".into(),
            workspace: "default".into(),
        };
        let now = Datetime::now();

        let entity = GraphEntityRow {
            id: RecordId::new(GRAPH_ENTITY_TABLE, "e1"),
            entity_id: "e1".into(),
            owner_id: scope.owner_id.clone(),
            workspace: scope.workspace.clone(),
            name: "Phoenix".into(),
            normalized_name: "phoenix".into(),
            entity_type: "project".into(),
            description: "The Rust rebuild".into(),
            source_chunk_ids: vec!["c1".into()],
            source_count: 1,
            degree: 0,
            pagerank: 0.0,
            community_id: None,
            valid_from: None,
            valid_to: None,
            created_at: now,
            updated_at: now,
        };
        repository
            .upsert_entity(entity.clone(), None, None)
            .await
            .expect("entity upserts");

        let found = repository
            .find_entity(&scope, "phoenix")
            .await
            .expect("find runs");
        assert_eq!(found.expect("entity exists").entity_id, "e1");

        let stats = repository.stats(&scope).await.expect("stats run");
        assert_eq!(stats.entities, 1);
    }

    fn chunk_row(chunk_id: &str, scope: &GraphScope, ordinal: i64) -> GraphChunkRow {
        GraphChunkRow {
            id: RecordId::new(GRAPH_CHUNK_TABLE, chunk_id.to_string()),
            chunk_id: chunk_id.to_string(),
            owner_id: scope.owner_id.clone(),
            workspace: scope.workspace.clone(),
            document_id: "parity-document".into(),
            ordinal,
            text: format!("chunk {chunk_id}"),
            token_estimate: 3,
            content_hash: format!("hash-{chunk_id}"),
            created_at: Datetime::now(),
        }
    }

    fn entity_row(entity_id: &str, scope: &GraphScope) -> GraphEntityRow {
        GraphEntityRow {
            id: RecordId::new(GRAPH_ENTITY_TABLE, entity_id.to_string()),
            entity_id: entity_id.to_string(),
            owner_id: scope.owner_id.clone(),
            workspace: scope.workspace.clone(),
            name: entity_id.to_string(),
            normalized_name: entity_id.to_ascii_lowercase(),
            entity_type: "concept".into(),
            description: String::new(),
            source_chunk_ids: Vec::new(),
            source_count: 0,
            degree: 0,
            pagerank: 0.0,
            community_id: None,
            valid_from: None,
            valid_to: None,
            created_at: Datetime::now(),
            updated_at: Datetime::now(),
        }
    }

    /// `chunks_for_entities` reads the `graph_mentions` edge table and extracts
    /// `record::id(in)` by hand. SurrealQL graph traversal
    /// (`<-graph_mentions<-graph_chunk`) must return the same chunk ids with
    /// the same per-chunk mention counts, and both must stay owner-scoped.
    #[tokio::test]
    async fn graph_traversal_matches_the_manual_mentions_join() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let repository = SurrealGraphRepository::from_engine(engine.clone());
        let scope = GraphScope {
            owner_id: format!("parity-owner-{}", uuid::Uuid::new_v4().simple()),
            workspace: "parity-workspace".into(),
        };
        let foreign = GraphScope {
            owner_id: format!("foreign-owner-{}", uuid::Uuid::new_v4().simple()),
            workspace: scope.workspace.clone(),
        };
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        let chunk_a = format!("chunk-a-{suffix}");
        let chunk_b = format!("chunk-b-{suffix}");
        let entity_a = format!("entity-a-{suffix}");
        let entity_b = format!("entity-b-{suffix}");
        let foreign_chunk = format!("chunk-foreign-{suffix}");

        for (ordinal, chunk_id) in [&chunk_a, &chunk_b].into_iter().enumerate() {
            repository
                .put_chunk(chunk_row(chunk_id, &scope, ordinal as i64), None, None)
                .await
                .expect("chunk upserts");
        }
        repository
            .put_chunk(chunk_row(&foreign_chunk, &foreign, 0), None, None)
            .await
            .expect("foreign chunk upserts");
        for entity_id in [&entity_a, &entity_b] {
            repository
                .upsert_entity(entity_row(entity_id, &scope), None, None)
                .await
                .expect("entity upserts");
        }

        repository
            .record_mention(&scope, &chunk_a, &entity_a)
            .await
            .expect("mention a->A");
        repository
            .record_mention(&scope, &chunk_a, &entity_b)
            .await
            .expect("mention a->B");
        repository
            .record_mention(&scope, &chunk_b, &entity_a)
            .await
            .expect("mention b->A");
        // The same parity entity is mentioned by another owner's chunk. Both
        // the manual join (edge owner) and the filtered traversal (chunk
        // owner) must exclude it.
        repository
            .record_mention(&foreign, &foreign_chunk, &entity_a)
            .await
            .expect("foreign mention");

        let hits = repository
            .chunks_for_entities(&scope, &[entity_a.clone(), entity_b.clone()], 10)
            .await
            .expect("manual mentions join");
        let mut manual: Vec<(String, i64)> = hits
            .iter()
            .map(|hit| (hit.chunk_id.clone(), hit.weight))
            .collect();
        manual.sort();

        let mut weights: HashMap<String, i64> = HashMap::new();
        for entity_id in [&entity_a, &entity_b] {
            let rows: Vec<Vec<String>> = engine
                .query_with(
                    "SELECT VALUE <-graph_mentions<-(graph_chunk WHERE owner_id = $owner AND workspace = $ws).chunk_id \
                     FROM $entity;",
                    vec![
                        ("entity", value(RecordId::new(GRAPH_ENTITY_TABLE, entity_id.clone()))),
                        ("owner", value(scope.owner_id.clone())),
                        ("ws", value(scope.workspace.clone())),
                    ],
                )
                .await
                .expect("graph traversal");
            for chunk_id in rows.into_iter().flatten() {
                *weights.entry(chunk_id).or_default() += 1;
            }
        }
        let mut traversal: Vec<(String, i64)> = weights.into_iter().collect();
        traversal.sort();

        let unfiltered: Vec<Vec<String>> = engine
            .query_with(
                "SELECT VALUE <-graph_mentions<-graph_chunk.chunk_id FROM $entity;",
                vec![(
                    "entity",
                    value(RecordId::new(GRAPH_ENTITY_TABLE, entity_a.clone())),
                )],
            )
            .await
            .expect("unfiltered traversal");
        assert!(
            unfiltered
                .into_iter()
                .flatten()
                .any(|chunk| chunk == foreign_chunk),
            "the owner predicate is what keeps the walk scoped: without it \
             traversal reaches another owner's chunk"
        );

        assert_eq!(manual, traversal, "traversal must match the manual join");
        assert_eq!(
            manual,
            vec![(chunk_a.clone(), 2), (chunk_b.clone(), 1)],
            "the seeded mention counts are pinned"
        );
        assert!(
            !manual.iter().any(|(chunk, _)| chunk == &foreign_chunk),
            "another owner's graph must never leak into the scoped read"
        );
    }
}
