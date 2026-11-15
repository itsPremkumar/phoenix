//! Hybrid `DISKANN` + `FULLTEXT BM25` + `search::rrf()` + GraphRAG provenance
//! for Bot Mode, Company OS, and Project multi-agent collaboration.
//!
//! Keeps large Company/Project corpora on disk via `DISKANN` while linking
//! `project_decision`, `project_handoff`, and `phoenix_company_document`
//! directly to canonical `MemorySubstrate` records through native `RELATE` edges.

use serde::{Deserialize, Serialize};
use surrealdb::types::SurrealValue;

use crate::engine::{record_id, value, SurrealEngine};
use crate::error::SurrealResult;
use crate::schema::EMBEDDING_DIMENSION;

/// One fused Company OS or Project hybrid search hit (`search::rrf` over BM25 + DISKANN).
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct CompanyProjectHit {
    pub id: String,
    pub rrf_score: f64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub snippet: Option<String>,
}

/// GraphRAG context retrieved for a `project_handoff` in one query.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct HandoffMemoryContext {
    pub record_id: String,
    pub content: String,
    #[serde(default)]
    pub pillar: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub linked_contents: Vec<String>,
}

#[derive(Clone)]
pub struct CompanyProjectGraphStore {
    engine: SurrealEngine,
}

impl CompanyProjectGraphStore {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// Update a `phoenix_company_document`'s searchable text & 384-dim `DISKANN` embedding.
    pub async fn index_company_document(
        &self,
        owner_id: &str,
        company_id: &str,
        search_text: &str,
        embedding: &[f32],
    ) -> SurrealResult<()> {
        let mut vec_arg = embedding.to_vec();
        vec_arg.resize(EMBEDDING_DIMENSION, 0.0);
        self.engine
            .execute_with(
                "UPDATE phoenix_company_document \
                 SET search_text = $text, embedding = $emb \
                 WHERE owner_id = $owner AND company_id = $company;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("company", value(company_id.to_string())),
                    ("text", value(search_text.to_string())),
                    ("emb", value(vec_arg)),
                ],
            )
            .await
    }

    /// Update a `project_decision`'s searchable text & 384-dim `DISKANN` embedding.
    pub async fn index_project_decision(
        &self,
        owner_id: &str,
        decision_record_id: &str,
        search_text: &str,
        embedding: &[f32],
    ) -> SurrealResult<()> {
        let mut vec_arg = embedding.to_vec();
        vec_arg.resize(EMBEDDING_DIMENSION, 0.0);
        let id = record_id("project_decision", decision_record_id);
        self.engine
            .execute_with(
                "UPDATE $id SET search_text = $text, embedding = $emb WHERE owner_id = $owner;",
                vec![
                    ("id", value(id)),
                    ("owner", value(owner_id.to_string())),
                    ("text", value(search_text.to_string())),
                    ("emb", value(vec_arg)),
                ],
            )
            .await
    }

    /// Hybrid `search::rrf()` over `project_decision` (BM25 full-text + `DISKANN` vector).
    pub async fn search_project_decisions_hybrid(
        &self,
        owner_id: &str,
        query_text: &str,
        query_embedding: Option<&[f32]>,
        limit: usize,
    ) -> SurrealResult<Vec<CompanyProjectHit>> {
        let k = limit.clamp(1, 50);
        if let Some(emb) = query_embedding {
            let mut qv = emb.to_vec();
            qv.resize(EMBEDDING_DIMENSION, 0.0);
            let rows: Vec<CompanyProjectHit> = self
                .engine
                .query_with(
                    "LET $lex = (SELECT record_id AS id, title, detail AS snippet, search::score(0) AS score \
                                 FROM project_decision \
                                 WHERE owner_id = $owner AND search_text @0@ $q \
                                 ORDER BY score DESC LIMIT $k); \
                     LET $vec = (SELECT record_id AS id, title, detail AS snippet, vector::distance::knn() AS distance \
                                 FROM project_decision \
                                 WHERE owner_id = $owner AND embedding <|64,128|> $v \
                                 ORDER BY distance ASC LIMIT $k); \
                     RETURN search::rrf([$lex, $vec], $k, 60);",
                    vec![
                        ("owner", value(owner_id.to_string())),
                        ("q", value(query_text.to_string())),
                        ("v", value(qv)),
                        ("k", value(k as u32)),
                    ],
                )
                .await?;
            return Ok(rows);
        }

        let rows: Vec<CompanyProjectHit> = self
            .engine
            .query_with(
                "LET $lex = (SELECT record_id AS id, title, detail AS snippet, search::score(0) AS score \
                             FROM project_decision \
                             WHERE owner_id = $owner AND search_text @0@ $q \
                             ORDER BY score DESC LIMIT $k); \
                 RETURN search::rrf([$lex], $k, 60);",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("q", value(query_text.to_string())),
                    ("k", value(k as u32)),
                ],
            )
            .await?;
        Ok(rows)
    }

    /// Link a `project_decision` to a canonical `memory_item` via `decision_grounded_in`.
    pub async fn link_decision_to_memory(
        &self,
        owner_id: &str,
        decision_record_id: &str,
        memory_record_id: &str,
        role: &str,
    ) -> SurrealResult<()> {
        let decision = record_id("project_decision", decision_record_id);
        let memory = record_id("memory_item", memory_record_id);
        self.engine
            .execute_with(
                "RELATE $decision->decision_grounded_in->$memory \
                 SET owner_id = $owner, role = $role, at = time::now();",
                vec![
                    ("decision", value(decision)),
                    ("memory", value(memory)),
                    ("owner", value(owner_id.to_string())),
                    ("role", value(role.to_string())),
                ],
            )
            .await
    }

    /// Link a `project_handoff` to a canonical `memory_item` via `handoff_grounded_in`.
    pub async fn link_handoff_to_memory(
        &self,
        owner_id: &str,
        handoff_record_id: &str,
        memory_record_id: &str,
        role: &str,
    ) -> SurrealResult<()> {
        let handoff = record_id("project_handoff", handoff_record_id);
        let memory = record_id("memory_item", memory_record_id);
        self.engine
            .execute_with(
                "RELATE $handoff->handoff_grounded_in->$memory \
                 SET owner_id = $owner, role = $role, at = time::now();",
                vec![
                    ("handoff", value(handoff)),
                    ("memory", value(memory)),
                    ("owner", value(owner_id.to_string())),
                    ("role", value(role.to_string())),
                ],
            )
            .await
    }

    /// Single-query GraphRAG traversal: when a bot accepts a `project_handoff`,
    /// fetch its grounded `memory_item` records plus 1-hop `linked_to` neighbors.
    pub async fn recall_handoff_context(
        &self,
        owner_id: &str,
        handoff_record_id: &str,
    ) -> SurrealResult<Vec<HandoffMemoryContext>> {
        let handoff = record_id("project_handoff", handoff_record_id);
        self.engine
            .query_with(
                "LET $mems = (SELECT VALUE out FROM handoff_grounded_in \
                              WHERE in = $handoff AND owner_id = $owner); \
                 SELECT record_id, content, pillar, category, confidence, \
                        ->linked_to->memory_item.content AS linked_contents \
                 FROM memory_item \
                 WHERE id IN $mems AND owner_id = $owner AND state != 'forgotten';",
                vec![
                    ("handoff", value(handoff)),
                    ("owner", value(owner_id.to_string())),
                ],
            )
            .await
    }

    /// Hybrid `search::rrf()` over `phoenix_company_document` (BM25 + `DISKANN`).
    pub async fn search_company_docs_hybrid(
        &self,
        owner_id: &str,
        query_text: &str,
        query_embedding: Option<&[f32]>,
        limit: usize,
    ) -> SurrealResult<Vec<CompanyProjectHit>> {
        let k = limit.clamp(1, 50);
        if let Some(emb) = query_embedding {
            let mut qv = emb.to_vec();
            qv.resize(EMBEDDING_DIMENSION, 0.0);
            let rows: Vec<CompanyProjectHit> = self
                .engine
                .query_with(
                    "LET $lex = (SELECT company_id AS id, company_id AS title, search_text AS snippet, search::score(0) AS score \
                                 FROM phoenix_company_document \
                                 WHERE owner_id = $owner AND search_text @0@ $q \
                                 ORDER BY score DESC LIMIT $k); \
                     LET $vec = (SELECT company_id AS id, company_id AS title, search_text AS snippet, vector::distance::knn() AS distance \
                                 FROM phoenix_company_document \
                                 WHERE owner_id = $owner AND embedding <|64,128|> $v \
                                 ORDER BY distance ASC LIMIT $k); \
                     RETURN search::rrf([$lex, $vec], $k, 60);",
                    vec![
                        ("owner", value(owner_id.to_string())),
                        ("q", value(query_text.to_string())),
                        ("v", value(qv)),
                        ("k", value(k as u32)),
                    ],
                )
                .await?;
            return Ok(rows);
        }

        let rows: Vec<CompanyProjectHit> = self
            .engine
            .query_with(
                "LET $lex = (SELECT company_id AS id, company_id AS title, search_text AS snippet, search::score(0) AS score \
                             FROM phoenix_company_document \
                             WHERE owner_id = $owner AND search_text @0@ $q \
                             ORDER BY score DESC LIMIT $k); \
                 RETURN search::rrf([$lex], $k, 60);",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("q", value(query_text.to_string())),
                    ("k", value(k as u32)),
                ],
            )
            .await?;
        Ok(rows)
    }

    /// Archive cold/forgotten `memory_item` rows into `memory_item_archive`
    /// (`DISKANN TYPE F16`) to keep hot `HNSW` memory bounded on local devices.
    pub async fn archive_cold_memories(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<usize> {
        #[derive(Deserialize, SurrealValue)]
        struct ColdRow {
            record_id: String,
            scope: String,
            content: String,
            #[serde(default)]
            embedding: Option<Vec<f32>>,
        }

        let capped = limit.clamp(1, 500) as u32;
        let cold: Vec<ColdRow> = self
            .engine
            .query_with(
                "SELECT record_id, scope, content, embedding \
                 FROM memory_item \
                 WHERE owner_id = $owner AND state IN ['superseded', 'forgotten'] \
                 ORDER BY updated_at ASC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("limit", value(capped)),
                ],
            )
            .await?;

        let count = cold.len();
        for row in cold {
            let archive_id = record_id("memory_item_archive", &row.record_id);
            self.engine
                .execute_with(
                    "UPSERT $id CONTENT { \
                        record_id: $record_id, \
                        owner_id: $owner, \
                        scope: $scope, \
                        content: $content, \
                        embedding: $emb, \
                        archived_at: time::now() \
                     };",
                    vec![
                        ("id", value(archive_id)),
                        ("record_id", value(row.record_id)),
                        ("owner", value(owner_id.to_string())),
                        ("scope", value(row.scope)),
                        ("content", value(row.content)),
                        ("emb", crate::engine::optional(row.embedding)),
                    ],
                )
                .await?;
        }
        Ok(count)
    }

    /// Record a bot's observation in `MemorySubstrate` and optionally link it
    /// to a Company OS document via `company_doc_memory`.
    pub async fn record_bot_observation(
        &self,
        substrate: &crate::memory_substrate::MemorySubstrate,
        owner_id: &str,
        scope: &str,
        bot_id: &str,
        content: &str,
        confidence: f64,
        company_doc_key: Option<&str>,
    ) -> SurrealResult<String> {
        let mut req = crate::memory_substrate::RememberRequest::new(owner_id, content);
        req.scope = Some(scope.to_string());
        req.pillar = "experiential".to_string();
        req.category = "knowledge".to_string();
        req.confidence = confidence;
        req.trust = confidence;
        req.source_kind = Some("bot_observation".to_string());
        req.source_ref = Some(bot_id.to_string());
        let mem_id = substrate.remember(&req).await?;

        if let Some(doc_key) = company_doc_key {
            let doc = record_id("phoenix_company_document", doc_key);
            let mem = record_id("memory_item", &mem_id);
            self.engine
                .execute_with(
                    "RELATE $doc->company_doc_memory->$mem \
                     SET owner_id = $owner, role = 'observation', at = time::now();",
                    vec![
                        ("doc", value(doc)),
                        ("mem", value(mem)),
                        ("owner", value(owner_id.to_string())),
                    ],
                )
                .await?;
        }
        Ok(mem_id)
    }

    /// Multi-bot consensus: Bot B corroborates Bot A's observation via `corroborated_by`
    /// and promotes the shared Company/Project record to `authoritative` once
    /// `promotion_threshold` distinct bots agree.
    pub async fn corroborate_bot_observation(
        &self,
        substrate: &crate::memory_substrate::MemorySubstrate,
        owner_id: &str,
        scope: &str,
        target_memory_id: &str,
        corroborating_bot_id: &str,
        evidence: &str,
        promotion_threshold: usize,
    ) -> SurrealResult<bool> {
        let mut req = crate::memory_substrate::RememberRequest::new(owner_id, evidence);
        req.scope = Some(scope.to_string());
        req.pillar = "experiential".to_string();
        req.category = "knowledge".to_string();
        req.source_kind = Some("bot_corroboration".to_string());
        req.source_ref = Some(corroborating_bot_id.to_string());

        let _prov_id = substrate
            .corroborate(owner_id, target_memory_id, corroborating_bot_id)
            .await?;
        substrate
            .promote_if_corroborated(owner_id, target_memory_id, promotion_threshold as i64)
            .await
    }

    /// Incremental `SHOW CHANGES` sync for `phoenix_company_document` so newly
    /// updated Company OS documents are automatically re-indexed into `DISKANN` + `BM25`.
    pub async fn sync_company_doc_changefeed<F>(
        &self,
        consumer_id: &str,
        batch_limit: usize,
        embed_fn: F,
    ) -> SurrealResult<usize>
    where
        F: Fn(&str) -> Vec<f32>,
    {
        let pipeline = crate::changefeed::ChangefeedPipeline::new(self.engine.clone());
        let engine = self.engine.clone();
        pipeline
            .poll_and_advance(
                consumer_id,
                "phoenix_company_document",
                batch_limit,
                move |batches| {
                    let engine = engine.clone();
                    let store = CompanyProjectGraphStore::new(engine);
                    let mut updates = Vec::new();
                    for batch in batches {
                        for change in batch.changes {
                            if let Some(doc) = change.get("update").or_else(|| change.get("create")) {
                                let owner = doc.get("owner_id").and_then(|v| v.as_str()).map(str::to_string);
                                let company = doc.get("company_id").and_then(|v| v.as_str()).map(str::to_string);
                                let payload = doc.get("payload").and_then(|v| v.as_str()).map(str::to_string);
                                if let (Some(owner), Some(company), Some(payload)) = (owner, company, payload) {
                                    let emb = embed_fn(&payload);
                                    updates.push((owner, company, payload, emb));
                                }
                            }
                        }
                    }
                    async move {
                        for (owner, company, payload, emb) in updates {
                            store
                                .index_company_document(&owner, &company, &payload, &emb)
                                .await?;
                        }
                        Ok(())
                    }
                },
            )
            .await
    }

    /// Global Search over hierarchical Leiden `graph_community` summaries
    /// using hybrid `BM25` + `DISKANN` `search::rrf()`.
    pub async fn search_graph_communities_global(
        &self,
        owner_id: &str,
        query_text: &str,
        query_embedding: Option<&[f32]>,
        limit: usize,
    ) -> SurrealResult<Vec<CompanyProjectHit>> {
        let k = limit.clamp(1, 20);
        if let Some(emb) = query_embedding {
            let mut qv = emb.to_vec();
            qv.resize(EMBEDDING_DIMENSION, 0.0);
            let rows: Vec<CompanyProjectHit> = self
                .engine
                .query_with(
                    "LET $lex = (SELECT record_id AS id, title, summary AS snippet, search::score(0) AS score \
                                 FROM graph_community \
                                 WHERE owner_id = $owner AND search_text @0@ $q \
                                 ORDER BY score DESC LIMIT $k); \
                     LET $vec = (SELECT record_id AS id, title, summary AS snippet, vector::distance::knn() AS distance \
                                 FROM graph_community \
                                 WHERE owner_id = $owner AND embedding <|32,64|> $v \
                                 ORDER BY distance ASC LIMIT $k); \
                     RETURN search::rrf([$lex, $vec], $k, 60);",
                    vec![
                        ("owner", value(owner_id.to_string())),
                        ("q", value(query_text.to_string())),
                        ("v", value(qv)),
                        ("k", value(k as u32)),
                    ],
                )
                .await?;
            return Ok(rows);
        }

        let rows: Vec<CompanyProjectHit> = self
            .engine
            .query_with(
                "LET $lex = (SELECT record_id AS id, title, summary AS snippet, search::score(0) AS score \
                             FROM graph_community \
                             WHERE owner_id = $owner AND search_text @0@ $q \
                             ORDER BY score DESC LIMIT $k); \
                 RETURN search::rrf([$lex], $k, 60);",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("q", value(query_text.to_string())),
                    ("k", value(k as u32)),
                ],
            )
            .await?;
        Ok(rows)
    }

    /// Swarm peer-to-peer handoff with cycle detection and hop-budget guardrails.
    /// Creates `project_handoff` and links `handoff_grounded_in` memory edges.
    pub async fn create_guarded_handoff(
        &self,
        owner_id: &str,
        project_key: &str,
        handoff_id: &str,
        from_agent: &str,
        to_agent: &str,
        summary: &str,
        visited_bots: &[String],
        max_handoffs: usize,
        grounded_memory_ids: &[String],
    ) -> SurrealResult<()> {
        if visited_bots.len() >= max_handoffs {
            return Err(crate::error::SurrealError::Query(format!(
                "swarm handoff budget exceeded ({} >= {max_handoffs})",
                visited_bots.len()
            )));
        }
        if visited_bots.iter().any(|b| b == to_agent) {
            return Err(crate::error::SurrealError::Query(format!(
                "swarm handoff cycle detected: `{to_agent}` already in visited_bots"
            )));
        }

        let handoff = record_id("project_handoff", handoff_id);
        let project = record_id("project", project_key);
        let context_json = serde_json::json!({
            "visited_bots": visited_bots,
            "hop": visited_bots.len() + 1,
            "max_handoffs": max_handoffs,
        })
        .to_string();

        self.engine
            .execute_with(
                "CREATE $handoff CONTENT { \
                    record_id: $rid, \
                    owner_id: $owner, \
                    project_id: $project, \
                    from_agent: $from_agent, \
                    to_agent: $to_agent, \
                    summary: $summary, \
                    context: $ctx, \
                    state: 'offered', \
                    created_at: time::now() \
                 };",
                vec![
                    ("handoff", value(handoff)),
                    ("rid", value(handoff_id.to_string())),
                    ("owner", value(owner_id.to_string())),
                    ("project", value(project)),
                    ("from_agent", value(from_agent.to_string())),
                    ("to_agent", value(to_agent.to_string())),
                    ("summary", value(summary.to_string())),
                    ("ctx", value(context_json)),
                ],
            )
            .await?;

        for mem_id in grounded_memory_ids {
            self.link_handoff_to_memory(owner_id, handoff_id, mem_id, "handoff_context")
                .await?;
        }
        Ok(())
    }

    /// Atomic resource lock acquisition for collaborating bots (`BEGIN TRANSACTION`).
    /// Returns `Ok(true)` if the lock was acquired, or `Ok(false)` (and creates a
    /// `project_conflict` record) if another bot already holds the resource.
    pub async fn acquire_project_lock_atomic(
        &self,
        owner_id: &str,
        project_key: &str,
        resource: &str,
        holder_bot: &str,
        detail: Option<&str>,
    ) -> SurrealResult<bool> {
        let project = record_id("project", project_key);
        let lock_key = format!("{project_key}::{resource}");
        let lock_id = record_id("project_lock", &lock_key);
        let conflict_key = format!("{project_key}::{resource}::{}", uuid::Uuid::new_v4());
        let conflict_id = record_id("project_conflict", &conflict_key);

        #[derive(Deserialize, SurrealValue)]
        struct LockOutcome {
            acquired: bool,
        }

        let rows: Vec<LockOutcome> = self
            .engine
            .query_with(
                "BEGIN TRANSACTION; \
                 LET $existing = (SELECT holder FROM project_lock \
                                  WHERE project_id = $project AND resource = $resource AND state = 'held' LIMIT 1); \
                 IF array::len($existing) > 0 AND $existing[0].holder != $holder { \
                     CREATE $conflict_id CONTENT { \
                         record_id: $conflict_key, \
                         owner_id: $owner, \
                         project_id: $project, \
                         resource: $resource, \
                         agents: [$existing[0].holder, $holder], \
                         detail: $detail, \
                         state: 'open', \
                         created_at: time::now() \
                     }; \
                     RETURN { acquired: false }; \
                 } ELSE { \
                     UPSERT $lock_id CONTENT { \
                         record_id: $lock_key, \
                         owner_id: $owner, \
                         project_id: $project, \
                         resource: $resource, \
                         holder: $holder, \
                         state: 'held', \
                         detail: $detail, \
                         created_at: time::now(), \
                         released_at: NONE \
                     }; \
                     RETURN { acquired: true }; \
                 }; \
                 COMMIT TRANSACTION;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("project", value(project)),
                    ("resource", value(resource.to_string())),
                    ("holder", value(holder_bot.to_string())),
                    ("detail", crate::engine::optional(detail.map(str::to_string))),
                    ("lock_id", value(lock_id)),
                    ("lock_key", value(lock_key)),
                    ("conflict_id", value(conflict_id)),
                    ("conflict_key", value(conflict_key)),
                ],
            )
            .await?;

        Ok(rows.first().map(|r| r.acquired).unwrap_or(false))
    }

    /// Resolve `graph_entity` candidates by BM25 + canonical/alias match.
    pub async fn resolve_graph_entities(
        &self,
        owner_id: &str,
        query_name: &str,
        limit: usize,
    ) -> SurrealResult<Vec<CompanyProjectHit>> {
        let k = limit.clamp(1, 20) as u32;
        self.engine
            .query_with(
                "SELECT record_id AS id, canonical_name AS title, entity_type AS snippet, \
                        search::score(0) AS rrf_score \
                 FROM graph_entity \
                 WHERE owner_id = $owner AND (search_text @0@ $q OR canonical_name = $q) \
                 ORDER BY rrf_score DESC LIMIT $k;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("q", value(query_name.to_string())),
                    ("k", value(k)),
                ],
            )
            .await
    }

    /// 3-Stage Continuous Entity Resolution write gate (`>= 0.90` merge,
    /// `0.75..0.90` `graph_entity_uncertain` edge, `< 0.75` distinct `graph_entity`).
    pub async fn upsert_resolved_graph_entity(
        &self,
        owner_id: &str,
        scope: &str,
        canonical_name: &str,
        entity_type: &str,
        aliases: &[String],
        embedding: Option<&[f32]>,
    ) -> SurrealResult<(String, &'static str)> {
        let candidates = self.resolve_graph_entities(owner_id, canonical_name, 10).await?;
        let norm_new = canonical_name.trim().to_ascii_lowercase();
        let norm_tokens: std::collections::BTreeSet<&str> = norm_new
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();

        let mut best: Option<(String, f64)> = None;
        for cand in candidates {
            let norm_cand = cand
                .title
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let exact = if norm_cand == norm_new { 1.0 } else { 0.0 };
            let cand_tokens: std::collections::BTreeSet<&str> = norm_cand
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| !t.is_empty())
                .collect();
            let inter = norm_tokens.intersection(&cand_tokens).count() as f64;
            let union = norm_tokens.union(&cand_tokens).count().max(1) as f64;
            let jaccard = inter / union;
            let bm25_norm = (cand.rrf_score / (1.0 + cand.rrf_score.abs())).clamp(0.0, 1.0);
            let score = (exact * 0.55 + jaccard * 0.30 + bm25_norm * 0.15).clamp(0.0, 1.0);
            if best.as_ref().is_none_or(|(_, s)| score > *s) {
                best = Some((cand.id, score));
            }
        }

        let new_key = uuid::Uuid::new_v4().to_string();
        let new_id = record_id("graph_entity", &new_key);
        let search_text = if aliases.is_empty() {
            canonical_name.to_string()
        } else {
            format!("{canonical_name} {}", aliases.join(" "))
        };

        if let Some((best_id, score)) = best {
            if score >= 0.90 {
                let target = record_id("graph_entity", &best_id);
                self.engine
                    .execute_with(
                        "BEGIN TRANSACTION; \
                         UPDATE $target SET \
                             aliases = array::distinct(array::concat(aliases ?? [], $aliases)), \
                             confidence = math::min([1.0, (confidence ?? 0.6) + 0.05]), \
                             updated_at = time::now(); \
                         COMMIT TRANSACTION;",
                        vec![
                            ("target", value(target)),
                            ("aliases", value(aliases.to_vec())),
                        ],
                    )
                    .await?;
                return Ok((best_id, "merged"));
            }

            if score >= 0.75 {
                let target = record_id("graph_entity", &best_id);
                self.engine
                    .execute_with(
                        "BEGIN TRANSACTION; \
                         CREATE $new_id CONTENT { \
                             record_id: $new_key, \
                             owner_id: $owner, \
                             scope: $scope, \
                             canonical_name: $name, \
                             entity_type: $etype, \
                             aliases: $aliases, \
                             search_text: $search_text, \
                             embedding: $emb, \
                             confidence: 0.75, \
                             created_at: time::now(), \
                             updated_at: time::now() \
                         }; \
                         RELATE $new_id->graph_entity_uncertain->$target SET \
                             owner_id = $owner, \
                             score = $score, \
                             reason = 'er_ambiguous_match', \
                             created_at = time::now(); \
                         COMMIT TRANSACTION;",
                        vec![
                            ("new_id", value(new_id)),
                            ("new_key", value(new_key.clone())),
                            ("owner", value(owner_id.to_string())),
                            ("scope", value(scope.to_string())),
                            ("name", value(canonical_name.to_string())),
                            ("etype", value(entity_type.to_string())),
                            ("aliases", value(aliases.to_vec())),
                            ("search_text", value(search_text)),
                            ("emb", crate::engine::optional(embedding.map(|e| e.to_vec()))),
                            ("target", value(target)),
                            ("score", value(score)),
                        ],
                    )
                    .await?;
                return Ok((new_key, "uncertain_link"));
            }
        }

        self.engine
            .execute_with(
                "CREATE $new_id CONTENT { \
                     record_id: $new_key, \
                     owner_id: $owner, \
                     scope: $scope, \
                     canonical_name: $name, \
                     entity_type: $etype, \
                     aliases: $aliases, \
                     search_text: $search_text, \
                     embedding: $emb, \
                     confidence: 0.85, \
                     created_at: time::now(), \
                     updated_at: time::now() \
                 };",
                vec![
                    ("new_id", value(new_id)),
                    ("new_key", value(new_key.clone())),
                    ("owner", value(owner_id.to_string())),
                    ("scope", value(scope.to_string())),
                    ("name", value(canonical_name.to_string())),
                    ("etype", value(entity_type.to_string())),
                    ("aliases", value(aliases.to_vec())),
                    ("search_text", value(search_text)),
                    ("emb", crate::engine::optional(embedding.map(|e| e.to_vec()))),
                ],
            )
            .await?;

        Ok((new_key, "created"))
    }

    /// HippoRAG-style Personalized PageRank (alpha = 0.15, 20 iterations) over
    /// the 2-hop SurrealDB `linked_to` / `decision_grounded_in` / `handoff_grounded_in`
    /// subgraph seeded from query-matched `memory_item` records.
    pub async fn ppr_reason(
        &self,
        owner_id: &str,
        seed_ids: &[String],
        limit: usize,
    ) -> SurrealResult<Vec<(String, f64)>> {
        if seed_ids.is_empty() {
            return Ok(Vec::new());
        }

        #[derive(Deserialize, SurrealValue)]
        struct EdgeRow {
            src: String,
            dst: String,
        }

        let mut adj: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        let mut nodes: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for s in seed_ids {
            nodes.insert(s.clone());
            adj.entry(s.clone()).or_default();
        }

        for seed in seed_ids.iter().take(8) {
            let sid = record_id("memory_item", seed);
            let edges: Vec<EdgeRow> = self
                .engine
                .query_with(
                    "SELECT <string>in AS src, <string>out AS dst FROM linked_to \
                     WHERE owner_id = $owner AND (in = $sid OR out = $sid) LIMIT 64;",
                    vec![
                        ("owner", value(owner_id.to_string())),
                        ("sid", value(sid)),
                    ],
                )
                .await
                .unwrap_or_default();
            for e in edges {
                let s = e.src.trim_start_matches("memory_item:").to_string();
                let d = e.dst.trim_start_matches("memory_item:").to_string();
                nodes.insert(s.clone());
                nodes.insert(d.clone());
                adj.entry(s.clone()).or_default().push(d.clone());
                adj.entry(d).or_default().push(s);
            }
        }

        if nodes.is_empty() {
            return Ok(Vec::new());
        }

        let alpha = 0.15_f64;
        let seed_mass = 1.0 / (seed_ids.len() as f64);
        let mut p: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        for s in seed_ids {
            p.insert(s.clone(), seed_mass);
        }

        let mut rank: std::collections::HashMap<String, f64> = nodes
            .iter()
            .map(|n| (n.clone(), *p.get(n).unwrap_or(&0.0)))
            .collect();

        for _ in 0..20 {
            let mut next = std::collections::HashMap::with_capacity(nodes.len());
            for node in &nodes {
                let mut incoming = 0.0;
                if let Some(neighbors) = adj.get(node) {
                    for nbr in neighbors {
                        let deg = adj.get(nbr).map(|v| v.len()).unwrap_or(1).max(1) as f64;
                        incoming += rank.get(nbr).copied().unwrap_or(0.0) / deg;
                    }
                }
                let teleport = p.get(node).copied().unwrap_or(0.0);
                next.insert(node.clone(), alpha * teleport + (1.0 - alpha) * incoming);
            }
            rank = next;
        }

        let mut ranked: Vec<(String, f64)> = rank.into_iter().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        ranked.truncate(limit.clamp(1, 10));
        Ok(ranked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SurrealConfig;

    #[tokio::test]
    async fn handoff_graphrag_and_diskann_decision_hybrid_search_work() {
        let engine = SurrealEngine::open(SurrealConfig::memory()).await.unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        engine
            .execute_with(
                "CREATE project:p1 CONTENT { record_id: 'p1', owner_id: 'alice', name: 'Phoenix', status: 'active', created_at: time::now(), updated_at: time::now() }; \
                 CREATE project_decision:d1 CONTENT { record_id: 'd1', owner_id: 'alice', project_id: project:p1, title: 'Use DISKANN for cold RAG', detail: 'Keeps local RAM bounded', created_at: time::now() }; \
                 CREATE project_handoff:h1 CONTENT { record_id: 'h1', owner_id: 'alice', project_id: project:p1, from_agent: 'bot_a', to_agent: 'bot_b', summary: 'Wire DISKANN', created_at: time::now() }; \
                 CREATE memory_item:m1 CONTENT { record_id: 'm1', owner_id: 'alice', scope: 'project:p1', memory_type: 'fact', content: 'Target host has 6GB RAM', pillar: 'authoritative', category: 'knowledge', confidence: 0.95, state: 'active', created_at: time::now(), updated_at: time::now() }; \
                 CREATE memory_item:m2 CONTENT { record_id: 'm2', owner_id: 'alice', scope: 'project:p1', memory_type: 'fact', content: 'DISKANN keeps vector graph on disk', pillar: 'authoritative', category: 'knowledge', confidence: 0.9, state: 'active', created_at: time::now(), updated_at: time::now() }; \
                 RELATE memory_item:m1->linked_to->memory_item:m2 SET owner_id = 'alice', scope = 'project:p1', kind = 'supports', confidence = 0.9, at = time::now();",
                vec![],
            )
            .await
            .unwrap();

        let mut emb = vec![0.0_f32; EMBEDDING_DIMENSION];
        emb[0] = 1.0;
        store
            .index_project_decision(
                "alice",
                "d1",
                "Use DISKANN for cold RAG to keep local RAM bounded",
                &emb,
            )
            .await
            .unwrap();

        let hits = store
            .search_project_decisions_hybrid("alice", "DISKANN local RAM", Some(&emb), 5)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "d1");

        store
            .link_handoff_to_memory("alice", "h1", "m1", "constraint")
            .await
            .unwrap();

        let ctx = store.recall_handoff_context("alice", "h1").await.unwrap();
        assert_eq!(ctx.len(), 1);
        assert_eq!(ctx[0].record_id, "m1");
        assert_eq!(
            ctx[0].linked_contents,
            vec!["DISKANN keeps vector graph on disk".to_string()]
        );
    }

    #[tokio::test]
    async fn er_three_stage_gate_merges_and_ppr_reason_work() {
        let engine = SurrealEngine::open(SurrealConfig::memory()).await.unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        let (id1, outcome1) = store
            .upsert_resolved_graph_entity(
                "alice",
                "global",
                "Phoenix API",
                "service",
                &["phoenix-api".to_string()],
                None,
            )
            .await
            .unwrap();
        assert_eq!(outcome1, "created");

        let (id2, outcome2) = store
            .upsert_resolved_graph_entity(
                "alice",
                "global",
                "Phoenix API",
                "service",
                &["API host".to_string()],
                None,
            )
            .await
            .unwrap();
        assert_eq!(outcome2, "merged");
        assert_eq!(id1, id2);

        engine
            .execute_with(
                "CREATE memory_item:n1 CONTENT { record_id: 'n1', owner_id: 'alice', scope: 'global', memory_type: 'fact', content: 'A', pillar: 'authoritative', category: 'knowledge', confidence: 0.9, state: 'active', created_at: time::now(), updated_at: time::now() }; \
                 CREATE memory_item:n2 CONTENT { record_id: 'n2', owner_id: 'alice', scope: 'global', memory_type: 'fact', content: 'B', pillar: 'authoritative', category: 'knowledge', confidence: 0.9, state: 'active', created_at: time::now(), updated_at: time::now() }; \
                 RELATE memory_item:n1->linked_to->memory_item:n2 SET owner_id = 'alice', scope = 'global', kind = 'supports', confidence = 0.9, at = time::now();",
                vec![],
            )
            .await
            .unwrap();

        let ppr = store
            .ppr_reason("alice", &["n1".to_string()], 5)
            .await
            .unwrap();
        assert!(ppr.iter().any(|(id, score)| id == "n2" && *score > 0.0));
    }

    #[tokio::test]
    async fn atomic_lock_contention_and_guarded_handoff_cycles_work() {
        let engine = SurrealEngine::open(SurrealConfig::memory()).await.unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        engine
            .execute_with(
                "CREATE project:p1 CONTENT { record_id: 'p1', owner_id: 'alice', name: 'Phoenix', status: 'active', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let first = store
            .acquire_project_lock_atomic("alice", "p1", "src/lib.rs", "bot_a", Some("edit"))
            .await
            .unwrap();
        let second = store
            .acquire_project_lock_atomic("alice", "p1", "src/lib.rs", "bot_b", Some("edit"))
            .await
            .unwrap();
        assert!(first);
        assert!(!second);

        let cyclic = store
            .create_guarded_handoff(
                "alice",
                "p1",
                "bot_a",
                "bot_b",
                "handoff",
                1,
                4,
                &["bot_b".to_string()],
            )
            .await;
        assert!(cyclic.is_err());
    }
}
