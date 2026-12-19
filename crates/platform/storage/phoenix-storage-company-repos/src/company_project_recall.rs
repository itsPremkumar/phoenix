use serde::{Deserialize, Serialize};
use surrealdb::types::SurrealValue;

use crate::changefeed;
use crate::engine::{record_id, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::schema::EMBEDDING_DIMENSION;

/// Record key of a changed `phoenix_company_document` row, taken from the
/// changefeed payload's `id` field (`table:key`; the key itself may contain
/// `:` so only the table prefix is stripped).
fn company_document_key(change: &serde_json::Value) -> Option<&str> {
    change
        .get("id")
        .and_then(|value| value.as_str())
        .and_then(|id| id.strip_prefix("phoenix_company_document:"))
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct CompanyProjectHit {
    pub id: String,
    pub rrf_score: f64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub snippet: Option<String>,
}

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

/// Inputs required to persist a guarded agent handoff.
#[derive(Debug, Clone, Copy)]
pub struct GuardedHandoffRequest<'a> {
    pub owner_id: &'a str,
    pub project_key: &'a str,
    pub handoff_id: &'a str,
    pub from_agent: &'a str,
    pub to_agent: &'a str,
    pub summary: &'a str,
    pub visited_bots: &'a [String],
    pub max_handoffs: usize,
    pub grounded_memory_ids: &'a [String],
}

#[derive(Clone)]
pub struct CompanyProjectGraphStore {
    engine: SurrealEngine,
}

impl CompanyProjectGraphStore {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// Index one company document by its own record key.
    ///
    /// Keyed by the changed record's id, never by `(owner, company)`: a
    /// changefeed replay must touch exactly the document that changed instead
    /// of overwriting every document of that company with one payload.
    pub async fn index_company_document(
        &self,
        document_key: &str,
        owner_id: &str,
        search_text: &str,
        embedding: &[f32],
    ) -> SurrealResult<()> {
        let mut vec_arg = embedding.to_vec();
        vec_arg.resize(EMBEDDING_DIMENSION, 0.0);
        let id = record_id("phoenix_company_document", document_key);
        self.engine
            .execute_with(
                "UPDATE $id SET search_text = $text, embedding = $emb \
                 WHERE owner_id = $owner;",
                vec![
                    ("id", value(id)),
                    ("owner", value(owner_id.to_string())),
                    ("text", value(search_text.to_string())),
                    ("emb", value(vec_arg)),
                ],
            )
            .await
    }

    /// Drop the searchable index fields of a deleted company document. A
    /// hard-deleted row is already gone (the update matches nothing); a
    /// soft-deleted one stops matching recall immediately.
    pub async fn clear_company_document_index(&self, document_key: &str) -> SurrealResult<()> {
        let id = record_id("phoenix_company_document", document_key);
        self.engine
            .execute_with(
                "UPDATE $id SET search_text = NONE, embedding = NONE;",
                vec![("id", value(id))],
            )
            .await
    }

    /// Authoritative full pass for the company-document changefeed consumer:
    /// recompute the searchable index fields of every company document from
    /// its stored payload.
    ///
    /// Idempotent by record id, so replaying retained changefeed entries after
    /// it is harmless. Returns the number of documents re-indexed.
    pub async fn reindex_all_company_documents<F>(&self, embed_fn: F) -> SurrealResult<usize>
    where
        F: Fn(&str) -> Vec<f32>,
    {
        #[derive(Deserialize, SurrealValue)]
        struct DocumentRow {
            id: String,
            owner_id: String,
            payload: String,
        }

        let rows: Vec<DocumentRow> = self
            .engine
            .query(
                "SELECT type::string(id) AS id, owner_id, payload FROM phoenix_company_document;",
            )
            .await?;
        let count = rows.len();
        for row in rows {
            let key = row
                .id
                .strip_prefix("phoenix_company_document:")
                .ok_or_else(|| {
                    SurrealError::Record(format!(
                        "company document row has an unexpected id: {}",
                        row.id
                    ))
                })?;
            self.index_company_document(
                key,
                &row.owner_id,
                &row.payload,
                &embed_fn(&row.payload),
            )
            .await?;
        }
        Ok(count)
    }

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
        if cold.is_empty() {
            return Ok(0);
        }
        // One statement for the whole batch instead of one round trip per row.
        #[derive(Serialize, SurrealValue)]
        struct ArchiveSeed {
            record_id: String,
            scope: String,
            content: String,
            embedding: Option<Vec<f32>>,
        }
        let rows: Vec<ArchiveSeed> = cold
            .into_iter()
            .map(|row| ArchiveSeed {
                record_id: row.record_id,
                scope: row.scope,
                content: row.content,
                embedding: row.embedding,
            })
            .collect();
        self.engine
            .execute_with(
                "FOR $row IN $rows { \
                     UPSERT type::record('memory_item_archive', $row.record_id) CONTENT { \
                         record_id: $row.record_id, \
                         owner_id: $owner, \
                         scope: $row.scope, \
                         content: $row.content, \
                         embedding: $row.embedding, \
                         archived_at: time::now() \
                     }; \
                 };",
                vec![
                    ("rows", value(rows)),
                    ("owner", value(owner_id.to_string())),
                ],
            )
            .await?;
        Ok(count)
    }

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

    /// Drain the company-document changefeed through the bounded catch-up
    /// pipeline, recovering a retention gap with the authoritative full pass.
    ///
    /// `cancel` is observed between pages: a cancelled run leaves the cursor
    /// exactly past the last applied page. Returns what the run did (state,
    /// processed count, whether a full pass ran).
    pub async fn sync_company_doc_changefeed<F, C>(
        &self,
        consumer_id: &str,
        batch_limit: usize,
        embed_fn: F,
        cancel: C,
    ) -> SurrealResult<changefeed::CatchUpOutcome>
    where
        F: Fn(&str) -> Vec<f32> + Clone,
        C: std::future::Future<Output = ()>,
    {
        let pipeline = changefeed::ChangefeedPipeline::new(self.engine.clone());
        let engine = self.engine.clone();
        let handler_embed = embed_fn.clone();
        let pass_engine = self.engine.clone();
        pipeline
            .recover_and_catch_up(
                consumer_id,
                "phoenix_company_document",
                changefeed::CatchUpBudget {
                    page_limit: batch_limit,
                    ..changefeed::CatchUpBudget::default()
                },
                cancel,
                move |batches| {
                    let engine = engine.clone();
                    let embed_fn = handler_embed.clone();
                    let store = CompanyProjectGraphStore::new(engine);
                    let mut updates = Vec::new();
                    let mut deletes = Vec::new();
                    let mut malformed: Option<String> = None;
                    for batch in batches {
                        for change in batch.changes {
                            if let Some(doc) =
                                change.get("update").or_else(|| change.get("create"))
                            {
                                let key = company_document_key(doc);
                                let owner = doc.get("owner_id").and_then(|v| v.as_str());
                                let payload = doc.get("payload").and_then(|v| v.as_str());
                                match (key, owner, payload) {
                                    (Some(key), Some(owner), Some(payload)) => {
                                        let emb = embed_fn(payload);
                                        updates.push((
                                            key.to_string(),
                                            owner.to_string(),
                                            payload.to_string(),
                                            emb,
                                        ));
                                    }
                                    _ => {
                                        malformed = Some(
                                            "a company document change is missing its record id, \
                                             owner or payload"
                                                .to_string(),
                                        );
                                    }
                                }
                            } else if let Some(deleted) = change.get("delete") {
                                if let Some(key) = company_document_key(deleted) {
                                    deletes.push(key.to_string());
                                }
                            }
                        }
                    }
                    async move {
                        if let Some(reason) = malformed {
                            return Err(SurrealError::Query(reason));
                        }
                        for (key, owner, payload, emb) in updates {
                            store
                                .index_company_document(&key, &owner, &payload, &emb)
                                .await?;
                        }
                        for key in deletes {
                            store.clear_company_document_index(&key).await?;
                        }
                        Ok(())
                    }
                },
                move || {
                    let store = CompanyProjectGraphStore::new(pass_engine.clone());
                    let embed_fn = embed_fn.clone();
                    async move {
                        // The count is deliberately unused: this crate has no
                        // tracing dependency, and the pipeline records the pass.
                        let _documents = store.reindex_all_company_documents(embed_fn).await?;
                        Ok(())
                    }
                },
            )
            .await
    }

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

    pub async fn create_guarded_handoff(
        &self,
        request: GuardedHandoffRequest<'_>,
    ) -> SurrealResult<()> {
        let GuardedHandoffRequest {
            owner_id,
            project_key,
            handoff_id,
            from_agent,
            to_agent,
            summary,
            visited_bots,
            max_handoffs,
            grounded_memory_ids,
        } = request;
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
                             entity_id: $new_key, \
                             name: $name, \
                             normalized_name: string::lowercase($name), \
                             workspace: $scope, \
                             owner_id: $owner, \
                             scope: $scope, \
                             canonical_name: $name, \
                             entity_type: $etype, \
                             aliases: $aliases, \
                             embedding: $emb, \
                             confidence: 0.75, \
                             created_at: time::now(), \
                             updated_at: time::now() \
                         }; \
                         RELATE $new_id->graph_entity_uncertain->$target SET \
                             owner_id = $owner, \
                             similarity = $score, \
                             reason = 'er_ambiguous_match', \
                             at = time::now(); \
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
                     entity_id: $new_key, \
                     name: $name, \
                     normalized_name: string::lowercase($name), \
                     workspace: $scope, \
                     owner_id: $owner, \
                     scope: $scope, \
                     canonical_name: $name, \
                     entity_type: $etype, \
                     aliases: $aliases, \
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

    // These integration tests need a real SurrealDB service. The embedded
    // engine is deliberately unavailable (see root AGENTS.md), so point them
    // at an isolated namespace on an external test server. Missing config is
    // a hard failure, never a skip or a weakened assertion.
    fn external_test_config(namespace: &str) -> SurrealConfig {
        let url = std::env::var("PHOENIX_TEST_SURREAL_ENDPOINT")
            .expect("set PHOENIX_TEST_SURREAL_ENDPOINT to an isolated test SurrealDB ws:// endpoint");
        SurrealConfig {
            endpoint: crate::config::SurrealEndpoint::Remote { url },
            namespace: format!("phoenix_test_{namespace}"),
            database: "test".to_string(),
            username: std::env::var("PHOENIX_SURREAL_USERNAME").ok(),
            password: std::env::var("PHOENIX_SURREAL_PASSWORD").ok(),
            tuning: Default::default(),
        }
    }

    #[tokio::test]
    async fn handoff_graphrag_and_diskann_decision_hybrid_search_work() {
        let engine = SurrealEngine::open(&external_test_config("handoff_graphrag"))
            .await
            .unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        engine
            .execute_with(
                "CREATE project:p1 CONTENT { record_id: 'p1', owner_id: 'alice', name: 'Phoenix', state: 'active', created_at: time::now(), updated_at: time::now() }; \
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
        let engine = SurrealEngine::open(&external_test_config("er_ppr"))
            .await
            .unwrap();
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
        let engine = SurrealEngine::open(&external_test_config("project_locks"))
            .await
            .unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        engine
            .execute_with(
                "CREATE project:p1 CONTENT { record_id: 'p1', owner_id: 'alice', name: 'Phoenix', state: 'active', created_at: time::now(), updated_at: time::now() };",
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

        let visited_bots = ["bot_b".to_string()];
        let cyclic = store
            .create_guarded_handoff(GuardedHandoffRequest {
                owner_id: "alice",
                project_key: "p1",
                handoff_id: "handoff",
                from_agent: "bot_a",
                to_agent: "bot_b",
                summary: "cyclic handoff",
                visited_bots: &visited_bots,
                max_handoffs: 4,
                grounded_memory_ids: &[],
            })
            .await;
        assert!(cyclic.is_err());
    }

    #[tokio::test]
    async fn company_doc_changefeed_indexes_by_record_id_and_replays_safely() {
        fn embed(text: &str) -> Vec<f32> {
            let mut vector = vec![0.0_f32; EMBEDDING_DIMENSION];
            vector[0] = text.len() as f32;
            vector
        }

        // A fresh isolated database per open: the changefeed history starts
        // clean, so the replay below is exactly this test's history.
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        // The schema keeps one document per (owner, company) with a unique
        // index, so the id-keyed write is exercised across two companies and
        // through an update, a delete and a replay.
        engine
            .execute_with(
                "UPSERT phoenix_company_document:doc1 CONTENT { owner_id: 'alice', company_id: 'acme', revision: 1, updated_at: 'r1', payload: 'alpha payload' }; \
                 UPSERT phoenix_company_document:doc2 CONTENT { owner_id: 'alice', company_id: 'globex', revision: 1, updated_at: 'r1', payload: 'beta payload' };",
                vec![],
            )
            .await
            .unwrap();

        let outcome = store
            .sync_company_doc_changefeed("company_doc_test", 100, embed, std::future::pending())
            .await
            .unwrap();
        assert!(
            outcome.processed >= 2,
            "both documents were consumed: {}",
            outcome.processed
        );

        let rows: Vec<serde_json::Value> = engine
            .query(
                "SELECT id, search_text FROM phoenix_company_document ORDER BY id;",
            )
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["search_text"], serde_json::json!("alpha payload"));
        assert_eq!(rows[1]["search_text"], serde_json::json!("beta payload"));

        engine
            .execute_with(
                "UPDATE phoenix_company_document:doc1 SET payload = 'alpha revised', revision = 2, updated_at = 'r2';",
                vec![],
            )
            .await
            .unwrap();
        store
            .sync_company_doc_changefeed("company_doc_test", 100, embed, std::future::pending())
            .await
            .unwrap();
        let rows: Vec<serde_json::Value> = engine
            .query(
                "SELECT id, search_text FROM phoenix_company_document ORDER BY id;",
            )
            .await
            .unwrap();
        assert_eq!(rows[0]["search_text"], serde_json::json!("alpha revised"));
        assert_eq!(
            rows[1]["search_text"],
            serde_json::json!("beta payload"),
            "an update of one document must not touch its company sibling"
        );

        engine
            .execute_with("DELETE phoenix_company_document:doc2;", vec![])
            .await
            .unwrap();
        store
            .sync_company_doc_changefeed("company_doc_test", 100, embed, std::future::pending())
            .await
            .unwrap();

        // A second consumer replays the whole history: every effect is an
        // upsert by source id, so the outcome is identical, not duplicated.
        store
            .sync_company_doc_changefeed(
                "company_doc_test_replay",
                100,
                embed,
                std::future::pending(),
            )
            .await
            .unwrap();
        let rows: Vec<serde_json::Value> = engine
            .query(
                "SELECT id, search_text FROM phoenix_company_document ORDER BY id;",
            )
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "the deleted document must not reappear");
        assert_eq!(rows[0]["search_text"], serde_json::json!("alpha revised"));
    }

    #[tokio::test]
    async fn company_doc_changefeed_recovers_a_retention_gap_with_a_full_pass() {
        fn embed(text: &str) -> Vec<f32> {
            let mut vector = vec![0.0_f32; EMBEDDING_DIMENSION];
            vector[0] = text.len() as f32;
            vector
        }

        let engine = SurrealEngine::open_isolated().await.unwrap();
        let store = CompanyProjectGraphStore::new(engine.clone());

        engine
            .execute_with(
                "UPSERT phoenix_company_document:doc1 CONTENT { owner_id: 'alice', company_id: 'acme', revision: 1, updated_at: 'r1', payload: 'alpha payload' }; \
                 UPSERT phoenix_company_document:doc2 CONTENT { owner_id: 'alice', company_id: 'globex', revision: 1, updated_at: 'r1', payload: 'beta payload' };",
                vec![],
            )
            .await
            .unwrap();

        // Nothing has indexed the documents yet, and the cursor sits below the
        // oldest retained change: only the authoritative full pass can rebuild
        // the index, so this proves the recovery path (not a replay) ran.
        crate::changefeed::ChangefeedPipeline::new(engine.clone())
            .advance_cursor("company_doc_gap", "phoenix_company_document", 1)
            .await
            .unwrap();

        let outcome = store
            .sync_company_doc_changefeed(
                "company_doc_gap",
                100,
                embed,
                std::future::pending(),
            )
            .await
            .unwrap();
        assert!(outcome.full_pass_ran, "the gap must be recovered: {outcome:?}");

        let rows: Vec<serde_json::Value> = engine
            .query(
                "SELECT id, search_text FROM phoenix_company_document ORDER BY id;",
            )
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["search_text"], serde_json::json!("alpha payload"));
        assert_eq!(rows[1]["search_text"], serde_json::json!("beta payload"));
    }
}
