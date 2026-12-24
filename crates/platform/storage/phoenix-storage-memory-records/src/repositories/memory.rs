use std::collections::{BTreeMap, HashMap};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::schema::{
    MEMORY_CONFLICT_TABLE, MEMORY_CONSOLIDATION_TABLE, MEMORY_RELATION_TABLE, MEMORY_TABLE,
    MEMORY_TRACE_TABLE, MEMORY_VECTOR_TABLE,
};

/// Upper bound for one episodic read. It matches the semantic read bound so an
/// export can page the whole tier; ordinary recall asks for far fewer.
const EPISODIC_READ_LIMIT: usize = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MemoryRecord {
    pub id: RecordId,
    pub record_id: String,
    pub memory_type: String,
    pub kind: String,
    pub scope: String,
    pub owner_id: String,
    pub workspace: Option<String>,
    pub agent_id: Option<String>,
    pub key: Option<String>,
    pub content: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub confidence: f64,
    pub salience: f64,
    pub importance: f64,
    pub uncertainty: f64,
    pub affect: surrealdb::types::Value,
    pub state: String,
    pub provenance: Vec<surrealdb::types::Value>,
    pub valid_from: Option<Datetime>,
    pub valid_to: Option<Datetime>,
    pub observed_at: Option<Datetime>,
    pub accessed_at: Option<Datetime>,
    pub access_count: i64,
    pub success_count: i64,
    pub failure_count: i64,
    pub last_reinforced_at: Option<Datetime>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
    pub expires_at: Option<Datetime>,
    pub content_hash: Option<String>,
    pub superseded_by: Option<String>,
    pub metadata: Option<surrealdb::types::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct PreferenceRecord {
    id: RecordId,
    preference_id: String,
    owner_id: String,
    scope: String,
    subject: String,
    key: String,
    value: String,
    category: String,
    sensitivity: String,
    consent: String,
    confidence: f64,
    source_kind: Option<String>,
    source_ref: Option<String>,
    created_at: Datetime,
    updated_at: Datetime,
    expires_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SummaryRecord {
    id: RecordId,
    summary_id: String,
    owner_id: String,
    scope: String,
    thread_id: Option<String>,
    kind: String,
    content: String,
    covers_from: Option<String>,
    covers_to: Option<String>,
    message_count: i64,
    source_ids: Vec<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct BeliefRecord {
    id: RecordId,
    belief_id: String,
    owner_id: String,
    scope: String,
    agent_id: Option<String>,
    proposition: String,
    subject: Option<String>,
    confidence: f64,
    status: String,
    evidence: Vec<String>,
    contra_evidence: Vec<String>,
    reason: Option<String>,
    created_at: Datetime,
    updated_at: Datetime,
    revised_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ExperienceRecord {
    id: RecordId,
    experience_id: String,
    owner_id: String,
    scope: String,
    situation: String,
    action: String,
    outcome: String,
    evidence: Vec<String>,
    success_count: i64,
    failure_count: i64,
    min_evidence: i64,
    enabled: bool,
    created_at: Datetime,
    updated_at: Datetime,
    last_used_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProceduralRecord {
    record_id: String,
    owner_id: String,
    scope: String,
    skill_id: String,
    title: String,
    steps: String,
    success_count: i64,
    failure_count: i64,
    created_at: Datetime,
    updated_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct EpisodicRecord {
    record_id: String,
    owner_id: String,
    scope: String,
    trace: String,
    content: String,
    outcome: Option<String>,
    strength: f64,
    sources: String,
    created_at: Datetime,
    expires_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SemanticRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    scope: String,
    subject: String,
    predicate: Option<String>,
    object: Option<String>,
    content: String,
    state: String,
    confidence: f64,
    sources: String,
    created_at: Datetime,
    updated_at: Option<Datetime>,
    superseded_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SemanticStateChange {
    id: String,
    expected_state: String,
    state: String,
    superseded_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SemanticConflictEvidence {
    id: RecordId,
    evidence_id: String,
    owner_id: String,
    scope: String,
    subject: String,
    predicate: String,
    record_a: String,
    record_b: String,
    detail: String,
    outcome: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct WorkingRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    scope: String,
    task_id: String,
    key: String,
    value: String,
    created_at: Datetime,
    expires_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProspectiveRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    scope: String,
    intent: String,
    state: String,
    trigger: String,
    due_at: Option<Datetime>,
    created_at: Datetime,
    completed_at: Option<Datetime>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct MemoryStateCount {
    state: String,
    total: i64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct MemoryScalarCount {
    total: i64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct VectorRecordId {
    record_id: String,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct MemoryProfileRecord {
    record_id: String,
    memory_type: String,
    source_kind: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct PendingProposalRecord {
    id: RecordId,
    proposal_id: String,
    owner_id: String,
    scope: String,
    kind: String,
    content: String,
    summary: Option<String>,
    tags: Vec<String>,
    confidence: f64,
    salience: f64,
    reason: String,
    source_ids: Vec<String>,
    created_at: Datetime,
    proposal_json: Option<String>,
}

fn belief_row(record: BeliefRecord) -> crate::BeliefRow {
    crate::BeliefRow {
        id: record.belief_id,
        scope: record.scope,
        agent_id: record.agent_id,
        proposition: record.proposition,
        subject: record.subject,
        confidence: record.confidence,
        status: record.status,
        evidence: record.evidence,
        contra_evidence: record.contra_evidence,
        reason: record.reason,
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.to_string(),
        revised_at: record.revised_at.map(|time| time.to_string()),
    }
}

fn experience_row(record: ExperienceRecord) -> crate::ExperienceRow {
    crate::ExperienceRow {
        id: record.experience_id,
        scope: record.scope,
        situation: record.situation,
        action: record.action,
        outcome: record.outcome,
        evidence: record.evidence,
        success_count: record.success_count,
        failure_count: record.failure_count,
        min_evidence: record.min_evidence,
        enabled: record.enabled,
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.to_string(),
        last_used_at: record.last_used_at.map(|time| time.to_string()),
    }
}

fn procedural_row(record: ProceduralRecord) -> crate::ProceduralRow {
    crate::ProceduralRow {
        id: record.record_id,
        scope: record.scope,
        skill_id: record.skill_id,
        title: record.title,
        steps: record.steps,
        success_count: record.success_count,
        failure_count: record.failure_count,
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.map(|time| time.to_string()),
    }
}

fn episodic_row(record: EpisodicRecord) -> crate::EpisodicRow {
    crate::EpisodicRow {
        id: record.record_id,
        scope: record.scope,
        trace: record.trace,
        content: record.content,
        outcome: record.outcome,
        strength: record.strength,
        sources: record.sources,
        created_at: record.created_at.to_string(),
        expires_at: record.expires_at.map(|time| time.to_string()),
    }
}

fn semantic_row(record: SemanticRecord) -> crate::SemanticRow {
    crate::SemanticRow {
        id: record.record_id,
        scope: record.scope,
        subject: record.subject,
        predicate: record.predicate,
        object: record.object,
        content: record.content,
        state: record.state,
        confidence: record.confidence,
        sources: record.sources,
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.map(|time| time.to_string()),
        superseded_by: record.superseded_by,
    }
}

fn working_row(record: WorkingRecord) -> crate::WorkingRow {
    crate::WorkingRow {
        id: record.record_id,
        scope: record.scope,
        task_id: record.task_id,
        key: record.key,
        value: record.value,
        created_at: record.created_at.to_string(),
        expires_at: record.expires_at.map(|time| time.to_string()),
    }
}

fn prospective_row(record: ProspectiveRecord) -> crate::ProspectiveRow {
    crate::ProspectiveRow {
        id: record.record_id,
        scope: record.scope,
        intent: record.intent,
        state: record.state,
        trigger: record.trigger,
        due_at: record.due_at.map(|time| time.to_string()),
        created_at: record.created_at.to_string(),
        completed_at: record.completed_at.map(|time| time.to_string()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MemoryHit {
    pub id: RecordId,
    pub record_id: String,
    pub content: String,
    pub summary: Option<String>,
    pub rrf_score: f64,
    pub bm25: Option<f64>,
    pub distance: Option<f64>,
    pub lexical_rank: Option<usize>,
    pub vector_rank: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MemoryEdge {
    pub in_id: RecordId,
    pub out_id: RecordId,
    pub kind: String,
    pub weight: f64,
    pub valid_from: Option<Datetime>,
    pub valid_to: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RecallTrace {
    pub trace_id: String,
    pub scope: String,
    pub owner_id: String,
    pub query: String,
    pub strategy: String,
    pub tiers: Vec<String>,
    pub hits: Vec<String>,
    pub candidates: Vec<String>,
    pub signals: Vec<surrealdb::types::Value>,
    pub duration_us: f64,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ConsolidationRecord {
    id: RecordId,
    proposal_id: String,
    owner_id: String,
    scope: String,
    plan: String,
    status: String,
    note: Option<String>,
    created_at: Datetime,
    applied_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ConflictRecord {
    id: RecordId,
    conflict_id: String,
    scope: String,
    owner_id: String,
    subject: String,
    predicate: Option<String>,
    left_id: String,
    right_id: String,
    record_a: String,
    record_b: String,
    detail: String,
    resolved: bool,
    kept_id: Option<String>,
    status: String,
    resolution: Option<String>,
    created_at: Datetime,
    resolved_at: Option<Datetime>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct ReviewBoundary {
    owner_id: String,
    scope: String,
}

#[derive(Debug, Clone)]
pub struct RecallQuery {
    pub text: String,
    pub owner_id: String,
    pub scope: String,
    pub all_scopes: bool,
    pub vector: Option<Vec<f32>>,
    pub limit: usize,
    pub candidate_pool: usize,
}

impl RecallQuery {
    pub fn lexical(text: &str, owner_id: &str, scope: &str, limit: usize) -> Self {
        Self {
            text: text.to_string(),
            owner_id: owner_id.to_string(),
            scope: scope.to_string(),
            all_scopes: false,
            vector: None,
            limit,
            candidate_pool: limit.saturating_mul(4).max(64),
        }
    }

    pub fn hybrid(text: &str, owner_id: &str, scope: &str, vector: Vec<f32>, limit: usize) -> Self {
        Self {
            text: text.to_string(),
            owner_id: owner_id.to_string(),
            scope: scope.to_string(),
            all_scopes: false,
            vector: Some(vector),
            limit,
            candidate_pool: limit.saturating_mul(4).max(64),
        }
    }
}

/// Canonical -> repository query. `candidate_pool` is derived from the
/// canonical limit exactly as `lexical`/`hybrid` do; an absent or wildcard
/// canonical scope becomes `all_scopes = true`.
impl From<&crate::memory_substrate::RecallQuery> for RecallQuery {
    fn from(query: &crate::memory_substrate::RecallQuery) -> Self {
        let limit = query.limit;
        let all_scopes = query
            .scope
            .as_deref()
            .map(|scope| scope.trim().is_empty() || scope == "*")
            .unwrap_or(true);
        Self {
            text: query.query_text.clone(),
            owner_id: query.owner.clone(),
            scope: query
                .scope
                .clone()
                .filter(|scope| !scope.trim().is_empty() && scope != "*")
                .unwrap_or_else(|| "*".to_string()),
            all_scopes,
            vector: (!query.query_vector.is_empty()).then(|| query.query_vector.clone()),
            limit,
            candidate_pool: limit.saturating_mul(4).max(64),
        }
    }
}

impl From<crate::memory_substrate::RecallQuery> for RecallQuery {
    fn from(query: crate::memory_substrate::RecallQuery) -> Self {
        Self::from(&query)
    }
}

/// Repository -> canonical query. A missing wildcard scope means
/// `all_scopes`; a named scope is carried in both `scope` and `workspace`.
impl From<&RecallQuery> for crate::memory_substrate::RecallQuery {
    fn from(query: &RecallQuery) -> Self {
        let wildcard = query.scope.trim().is_empty() || query.scope == "*";
        let scope = if query.all_scopes || wildcard {
            None
        } else {
            Some(query.scope.clone())
        };
        Self {
            owner: query.owner_id.clone(),
            workspace: if wildcard {
                String::new()
            } else {
                query.scope.clone()
            },
            scope,
            project: String::new(),
            query_text: query.text.clone(),
            query_vector: query.vector.clone().unwrap_or_default(),
            limit: query.limit,
            weights: crate::memory_substrate::RecallWeights::default(),
            graph_depth: 1,
            include_uncertain: false,
            category: None,
            about: None,
            valid_from: None,
            valid_until: None,
            order: crate::memory_substrate::RecallOrder::Relevance,
        }
    }
}

impl From<RecallQuery> for crate::memory_substrate::RecallQuery {
    fn from(query: RecallQuery) -> Self {
        Self::from(&query)
    }
}

#[derive(Debug, Clone)]
pub struct RecallResult {
    pub hits: Vec<MemoryHit>,
    pub trace: RecallTrace,
}

#[derive(Clone)]
pub struct SurrealMemoryStore {
    engine: SurrealEngine,
    repository_owner: Option<String>,
}

impl SurrealMemoryStore {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            repository_owner: None,
        }
    }

    fn repository_owner(&self) -> phoenix_core::Result<&str> {
        self.repository_owner.as_deref().ok_or_else(|| {
            phoenix_core::PhoenixError::Config(
                "SurrealDB memory repository must be bound to an owner before use".into(),
            )
        })
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    pub fn substrate(&self) -> crate::memory_substrate::MemorySubstrate {
        crate::memory_substrate::MemorySubstrate::new(self.engine.clone())
    }

    pub async fn write_phoenix_row(
        &self,
        owner_id: &str,
        row: &crate::MemoryRow,
    ) -> SurrealResult<()> {
        let record = memory_record_from_row(owner_id, row)?;
        let vector = match (&row.embedding, row.embedding_dim) {
            (Some(bytes), Some(dimension)) => Some(embedding_from_bytes(bytes, dimension)?),
            (None, None) => None,
            _ => {
                return Err(SurrealError::Record(format!(
                    "memory {} has an incomplete embedding and dimension pair",
                    row.id
                )));
            }
        };
        self.write(&record).await?;
        match vector {
            Some(vector) => {
                self.set_embedding(
                    &row.id,
                    owner_id,
                    &row.scope,
                    &vector,
                    row.embedding_model.as_deref(),
                    row.content_hash.as_deref(),
                )
                .await?;
            }
            None => {
                self.engine
                    .db()
                    .delete::<Option<surrealdb::types::Value>>(Self::vector_id(&row.id))
                    .await
                    .map_err(|error| {
                        SurrealError::Record(format!(
                            "cannot remove the stale derived vector for {}: {error}",
                            row.id
                        ))
                    })?;
            }
        }
        Ok(())
    }

    pub async fn get_phoenix_row(
        &self,
        owner_id: &str,
        record_id: &str,
    ) -> SurrealResult<Option<crate::MemoryRow>> {
        let records: Vec<MemoryRecord> = self
            .engine
            .query_with(
                "SELECT * FROM $id WHERE owner_id = $owner;",
                vec![
                    ("id", value(Self::record_id(record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await?;
        let Some(record) = records.into_iter().next() else {
            return Ok(None);
        };
        let vectors: Vec<MemoryVectorRecord> = self
            .engine
            .query_with(
                "SELECT embedding, embedding_dim, embedding_model FROM memory_vector \
                 WHERE id = $vector AND owner_id = $owner LIMIT 1;",
                vec![
                    ("vector", value(Self::vector_id(record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await?;
        let mut row = memory_row_from_record(record)?;
        if let Some(vector) = vectors.into_iter().next() {
            let dimension = usize::try_from(vector.embedding_dim).map_err(|_| {
                SurrealError::Record(format!("invalid embedding dimension for {record_id}"))
            })?;
            if vector.embedding.len() != dimension {
                return Err(SurrealError::Record(format!(
                    "stored embedding for {record_id} has {} values but declares {dimension}",
                    vector.embedding.len()
                )));
            }
            row.embedding = Some(
                vector
                    .embedding
                    .into_iter()
                    .flat_map(|value| (value as f32).to_le_bytes())
                    .collect(),
            );
            row.embedding_dim = Some(dimension as i64);
            row.embedding_model = vector.embedding_model;
        }
        Ok(Some(row))
    }

    pub async fn list_phoenix_rows(
        &self,
        owner_id: &str,
        filter: &crate::MemoryRecordFilter,
        limit: usize,
    ) -> SurrealResult<Vec<crate::MemoryRow>> {
        let valid_at = filter.valid_at.as_deref().map(parse_datetime).transpose()?;
        let records: Vec<MemoryRecord> = self
            .engine
            .query_with(
                "SELECT * FROM memory_item \
                 WHERE owner_id = $owner \
                   AND ($kind = NONE OR memory_type = $kind) \
                   AND memory_type NOTINSIDE $excluded_kinds \
                   AND ($scope = NONE OR scope = $scope) \
                   AND ($agent = NONE OR agent_id = $agent) \
                   AND ($state = NONE OR state = $state) \
                   AND (!$live_only OR (state = 'active' AND \
                       (expires_at = NONE OR expires_at > time::now()) \
                       AND superseded_by = NONE)) \
                   AND ($valid_at = NONE OR ((valid_from = NONE OR valid_from <= $valid_at) \
                       AND (valid_to = NONE OR valid_to > $valid_at))) \
                   AND ($contains = NONE OR \
                       string::contains(string::lowercase(search_text), string::lowercase($contains)) \
                       OR array::any(tags, |$tag| string::contains( \
                           string::lowercase($tag), string::lowercase($contains)))) \
                 ORDER BY importance DESC, salience DESC, updated_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("kind", crate::engine::optional(filter.kind.as_deref())),
                    ("excluded_kinds", value(filter.excluded_kinds.clone())),
                    ("scope", crate::engine::optional(filter.scope.as_deref())),
                    ("agent", crate::engine::optional(filter.agent_id.as_deref())),
                    ("state", crate::engine::optional(filter.state.as_deref())),
                    ("live_only", value(filter.live_only)),
                    ("valid_at", crate::engine::optional(valid_at)),
                    (
                        "contains",
                        crate::engine::optional(filter.contains.as_deref()),
                    ),
                    ("limit", value(limit.clamp(1, 2_000) as i64)),
                ],
            )
            .await?;
        records.into_iter().map(memory_row_from_record).collect()
    }

    pub async fn recall_phoenix_rows(
        &self,
        owner_id: &str,
        scope: &str,
        text: &str,
        vector: Option<Vec<f32>>,
        limit: usize,
    ) -> SurrealResult<(Vec<(crate::MemoryRow, MemoryHit)>, RecallTrace)> {
        let query = match vector {
            Some(vector) => RecallQuery::hybrid(text, owner_id, scope, vector, limit),
            None => RecallQuery::lexical(text, owner_id, scope, limit),
        };
        self.rows_from_recall(query).await
    }

    pub async fn recall_phoenix_rows_all_scopes(
        &self,
        owner_id: &str,
        text: &str,
        vector: Option<Vec<f32>>,
        limit: usize,
    ) -> SurrealResult<(Vec<(crate::MemoryRow, MemoryHit)>, RecallTrace)> {
        let mut query = match vector {
            Some(vector) => RecallQuery::hybrid(text, owner_id, "*", vector, limit),
            None => RecallQuery::lexical(text, owner_id, "*", limit),
        };
        query.all_scopes = true;
        self.rows_from_recall(query).await
    }

    async fn rows_from_recall(
        &self,
        query: RecallQuery,
    ) -> SurrealResult<(Vec<(crate::MemoryRow, MemoryHit)>, RecallTrace)> {
        let result = self.recall(&query).await?;
        let mut rows = Vec::with_capacity(result.hits.len());
        for hit in result.hits {
            if let Some(row) = self
                .get_phoenix_row(&query.owner_id, &hit.record_id)
                .await?
            {
                rows.push((row, hit));
            }
        }
        Ok((rows, result.trace))
    }

    async fn verify_review_record_owner(
        &self,
        id: RecordId,
        owner_id: &str,
        scope: &str,
    ) -> SurrealResult<()> {
        let records: Vec<ReviewBoundary> = self
            .engine
            .query_with("SELECT owner_id, scope FROM $id;", vec![("id", value(id))])
            .await?;
        if records
            .first()
            .is_some_and(|record| record.owner_id != owner_id || record.scope != scope)
        {
            return Err(SurrealError::Record(
                "a review record cannot be moved to another owner or scope".into(),
            ));
        }
        Ok(())
    }

    pub async fn insert_memory_conflict(
        &self,
        owner_id: &str,
        row: &crate::MemoryConflictRow,
    ) -> SurrealResult<()> {
        let id = RecordId::new(MEMORY_CONFLICT_TABLE, row.id.clone());
        self.verify_review_record_owner(id.clone(), owner_id, &row.scope)
            .await?;
        let resolved = row.status != "open";
        let record = ConflictRecord {
            id: id.clone(),
            conflict_id: row.id.clone(),
            scope: row.scope.clone(),
            owner_id: owner_id.to_string(),
            subject: row.subject.clone(),
            predicate: row.predicate.clone(),
            left_id: row.record_a.clone(),
            right_id: row.record_b.clone(),
            record_a: row.record_a.clone(),
            record_b: row.record_b.clone(),
            detail: row.detail.clone(),
            resolved,
            kept_id: None,
            status: row.status.clone(),
            resolution: row.resolution.clone(),
            created_at: parse_datetime(&row.created_at)?,
            resolved_at: row.resolved_at.as_deref().map(parse_datetime).transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<ConflictRecord>>(id)
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store memory conflict: {error}"))
            })?;
        Ok(())
    }

    pub async fn list_memory_conflicts(
        &self,
        owner_id: &str,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<crate::MemoryConflictRow>> {
        let query = match status {
            Some(_) => {
                "SELECT * FROM memory_conflict WHERE owner_id = $owner AND scope = $scope AND status = $status ORDER BY created_at DESC LIMIT $limit;"
            }
            None => {
                "SELECT * FROM memory_conflict WHERE owner_id = $owner AND scope = $scope ORDER BY created_at DESC LIMIT $limit;"
            }
        };
        let mut params = vec![
            ("owner", value(owner_id)),
            ("scope", value(scope)),
            ("limit", value(limit.clamp(1, 500) as i64)),
        ];
        if let Some(status) = status {
            params.push(("status", value(status)));
        }
        let records: Vec<ConflictRecord> = self.engine.query_with(query, params).await?;
        Ok(records.into_iter().map(conflict_row).collect())
    }

    pub async fn resolve_memory_conflict(
        &self,
        owner_id: &str,
        conflict_id: &str,
        status: &str,
        resolution: &str,
    ) -> SurrealResult<bool> {
        let updated: Vec<ConflictRecord> = self
            .engine
            .query_with(
                "UPDATE memory_conflict SET status = $status, resolution = $resolution, resolved = true, resolved_at = $now WHERE owner_id = $owner AND conflict_id = $id AND status = 'open' RETURN AFTER;",
                vec![
                    ("owner", value(owner_id)),
                    ("id", value(conflict_id)),
                    ("status", value(status)),
                    ("resolution", value(resolution)),
                    ("now", value(now())),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    pub async fn insert_consolidation_proposal(
        &self,
        owner_id: &str,
        row: &crate::ConsolidationProposalRow,
    ) -> SurrealResult<()> {
        if !matches!(row.status.as_str(), "pending" | "applied" | "rejected") {
            return Err(SurrealError::Record(
                "consolidation status must be pending, applied, or rejected".into(),
            ));
        }
        let id = RecordId::new(MEMORY_CONSOLIDATION_TABLE, row.id.clone());
        self.verify_review_record_owner(id.clone(), owner_id, &row.scope)
            .await?;
        let record = ConsolidationRecord {
            id: id.clone(),
            proposal_id: row.id.clone(),
            owner_id: owner_id.to_string(),
            scope: row.scope.clone(),
            plan: row.plan.clone(),
            status: row.status.clone(),
            note: row.note.clone(),
            created_at: parse_datetime(&row.created_at)?,
            applied_at: row.applied_at.as_deref().map(parse_datetime).transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<ConsolidationRecord>>(id)
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store consolidation proposal: {error}"))
            })?;
        Ok(())
    }

    pub async fn get_consolidation_proposal(
        &self,
        owner_id: &str,
        proposal_id: &str,
    ) -> SurrealResult<Option<crate::ConsolidationProposalRow>> {
        let id = RecordId::new(MEMORY_CONSOLIDATION_TABLE, proposal_id);
        let rows: Vec<ConsolidationRecord> = self
            .engine
            .query_with(
                "SELECT * FROM $id WHERE owner_id = $owner;",
                vec![("id", value(id)), ("owner", value(owner_id))],
            )
            .await?;
        Ok(rows.into_iter().next().map(consolidation_row))
    }

    pub async fn list_consolidation_proposals(
        &self,
        owner_id: &str,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<crate::ConsolidationProposalRow>> {
        let query = match status {
            Some(_) => {
                "SELECT * FROM memory_consolidation WHERE owner_id = $owner AND scope = $scope AND status = $status ORDER BY created_at DESC LIMIT $limit;"
            }
            None => {
                "SELECT * FROM memory_consolidation WHERE owner_id = $owner AND scope = $scope ORDER BY created_at DESC LIMIT $limit;"
            }
        };
        let mut params = vec![
            ("owner", value(owner_id)),
            ("scope", value(scope)),
            ("limit", value(limit.clamp(1, 500) as i64)),
        ];
        if let Some(status) = status {
            params.push(("status", value(status)));
        }
        let rows: Vec<ConsolidationRecord> = self.engine.query_with(query, params).await?;
        Ok(rows.into_iter().map(consolidation_row).collect())
    }

    pub async fn resolve_consolidation_proposal(
        &self,
        owner_id: &str,
        proposal_id: &str,
        status: &str,
        note: Option<&str>,
    ) -> SurrealResult<bool> {
        if !matches!(status, "applied" | "rejected") {
            return Err(SurrealError::Record(
                "consolidation resolution must be applied or rejected".into(),
            ));
        }
        let query = if note.is_some() {
            "UPDATE memory_consolidation SET status = $status, note = $note, applied_at = $now WHERE owner_id = $owner AND proposal_id = $id AND status = 'pending' RETURN AFTER;"
        } else {
            "UPDATE memory_consolidation SET status = $status, applied_at = $now WHERE owner_id = $owner AND proposal_id = $id AND status = 'pending' RETURN AFTER;"
        };
        let mut params = vec![
            ("owner", value(owner_id)),
            ("id", value(proposal_id)),
            ("status", value(status)),
            ("now", value(now())),
        ];
        if let Some(note) = note {
            params.push(("note", value(note)));
        }
        let updated: Vec<ConsolidationRecord> = self.engine.query_with(query, params).await?;
        Ok(!updated.is_empty())
    }

    pub async fn write_text(
        &self,
        owner_id: &str,
        scope: &str,
        memory_type: &str,
        content: &str,
        summary: Option<&str>,
        tags: Vec<String>,
    ) -> SurrealResult<String> {
        if content.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory content must not be empty".to_string(),
            ));
        }
        let record_id = uuid::Uuid::new_v4().to_string();
        let timestamp = now();
        let mut affect = surrealdb::types::Object::new();
        affect.insert("valence", 0.0f64);
        affect.insert("arousal", 0.0f64);
        affect.insert("label", "neutral");
        let record = MemoryRecord {
            id: Self::record_id(&record_id),
            record_id: record_id.clone(),
            memory_type: memory_type.to_string(),
            kind: memory_type.to_string(),
            scope: scope.to_string(),
            owner_id: owner_id.to_string(),
            workspace: None,
            agent_id: None,
            key: None,
            content: content.to_string(),
            summary: summary.map(str::to_string),
            tags,
            source_kind: Some("explicit".to_string()),
            source_ref: Some("phoenix-cli".to_string()),
            confidence: 0.5,
            salience: 0.5,
            importance: 0.5,
            uncertainty: 0.0,
            affect: surrealdb::types::Value::from(affect),
            state: "active".to_string(),
            provenance: Vec::new(),
            valid_from: None,
            valid_to: None,
            observed_at: Some(timestamp),
            accessed_at: None,
            access_count: 0,
            success_count: 0,
            failure_count: 0,
            last_reinforced_at: None,
            created_at: timestamp,
            updated_at: timestamp,
            expires_at: None,
            content_hash: None,
            superseded_by: None,
            metadata: None,
        };
        let embedder = crate::support::HashingEmbedding::default();
        let embedding = embedder.embed_sync(content);
        if embedding.len() != crate::schema::EMBEDDING_DIMENSION {
            return Err(SurrealError::Record(
                "the local embedder dimension does not match the SurrealDB index".to_string(),
            ));
        }
        let vector_id = Self::vector_id(&record_id);
        let embedding: Vec<f64> = embedding.into_iter().map(f64::from).collect();
        self.engine
            .execute_with(
                "BEGIN TRANSACTION; \
                 UPSERT $item CONTENT $record; \
                 UPSERT $vector SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                     embedding = $embedding, embedding_dim = $dimension, \
                     embedding_model = $model, content_hash = NONE, updated_at = time::now(); \
                 COMMIT TRANSACTION;",
                vec![
                    ("item", value(record.id.clone())),
                    ("record", value(record)),
                    ("vector", value(vector_id)),
                    ("record_id", value(record_id.clone())),
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("embedding", value(embedding)),
                    (
                        "dimension",
                        value(crate::schema::EMBEDDING_DIMENSION as i64),
                    ),
                    ("model", value(embedder.model_name())),
                ],
            )
            .await?;
        Ok(record_id)
    }

    fn record_id(id: &str) -> RecordId {
        RecordId::new(MEMORY_TABLE, id)
    }

    fn vector_id(id: &str) -> RecordId {
        RecordId::new(MEMORY_VECTOR_TABLE, id)
    }

    /// Rewrites one record's full-text document from its row and returns the
    /// stored document (`None` when the record does not exist).
    ///
    /// `search_text` is a schema-computed field, so the database ignores any
    /// caller-supplied text and derives the document from content/summary/tags
    /// on every write: the write itself is what reindexes the record.
    async fn rewrite_fts_document(&self, record_id: &str) -> SurrealResult<Option<String>> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct DocumentRow {
            search_text: Option<String>,
        }
        let rows: Vec<DocumentRow> = self
            .engine
            .query_with(
                "UPDATE memory_item SET search_text = \
                 string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' ')) \
                 WHERE id = $id AND owner_id = $owner RETURN AFTER;",
                vec![
                    ("id", value(Self::record_id(record_id))),
                    ("owner", value(self.repository_owner()?)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next().and_then(|row| row.search_text))
    }

    pub async fn write(&self, record: &MemoryRecord) -> SurrealResult<()> {
        let id = Self::record_id(&record.record_id);
        let existing: Vec<MemoryBoundary> = self
            .engine
            .query_with(
                "SELECT owner_id, scope FROM $id;",
                vec![("id", value(id.clone()))],
            )
            .await?;
        if existing.first().is_some_and(|boundary| {
            boundary.owner_id != record.owner_id || boundary.scope != record.scope
        }) {
            return Err(SurrealError::Record(
                "a memory ID cannot be moved to another owner or scope".to_string(),
            ));
        }
        let mut body = record.clone();
        body.id = id.clone();
        self.engine
            .db()
            .upsert::<Option<MemoryRecord>>(id)
            .content(body)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot write a memory record: {error}"))
            })?;
        Ok(())
    }

    pub async fn get(&self, record_id: &str) -> SurrealResult<Option<MemoryRecord>> {
        let id = Self::record_id(record_id);
        let records: Vec<MemoryRecord> = self
            .engine
            .query_with("SELECT * FROM $id;", vec![("id", value(id))])
            .await?;
        Ok(records.into_iter().next())
    }

    pub async fn list(
        &self,
        owner_id: &str,
        scope: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn set_embedding(
        &self,
        record_id: &str,
        owner_id: &str,
        scope: &str,
        vector: &[f32],
        model: Option<&str>,
        content_hash: Option<&str>,
    ) -> SurrealResult<()> {
        if vector.len() != crate::schema::EMBEDDING_DIMENSION
            || vector.iter().any(|item| !item.is_finite())
        {
            return Err(SurrealError::Record(format!(
                "embedding must contain exactly {} finite values",
                crate::schema::EMBEDDING_DIMENSION
            )));
        }
        let id = Self::record_id(record_id);
        let record: Vec<MemoryBoundary> = self
            .engine
            .query_with(
                "SELECT owner_id, scope FROM $id WHERE owner_id = $owner AND scope = $scope AND state = 'active';",
                vec![
                    ("id", value(id.clone())),
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                ],
            )
            .await?;
        if record.is_empty() {
            return Err(SurrealError::Record(
                "cannot attach an embedding to a missing or out-of-scope memory".to_string(),
            ));
        }
        let vector_id = Self::vector_id(record_id);
        let embedding: Vec<f64> = vector.iter().map(|item| *item as f64).collect();
        self.engine
            .execute_with(
                "UPSERT $id SET record_id = $record, owner_id = $owner, scope = $scope, \
                 embedding = $embedding, embedding_dim = $dim, embedding_model = $model, \
                 content_hash = $hash, updated_at = time::now() RETURN NONE;",
                vec![
                    ("id", value(vector_id)),
                    ("record", value(record_id)),
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("embedding", value(embedding)),
                    ("dim", value(vector.len() as i64)),
                    (
                        "model",
                        match model {
                            Some(model) => value(model),
                            None => surrealdb::types::Value::None,
                        },
                    ),
                    (
                        "hash",
                        match content_hash {
                            Some(hash) => value(hash),
                            None => surrealdb::types::Value::None,
                        },
                    ),
                ],
            )
            .await
    }

    pub async fn recall(&self, query: &RecallQuery) -> SurrealResult<RecallResult> {
        let started = std::time::Instant::now();
        let pool = query.candidate_pool.clamp(1, 512);
        let limit = query.limit.clamp(1, 256);

        if query.vector.as_ref().is_some_and(|vector| {
            vector.len() != crate::schema::EMBEDDING_DIMENSION
                || vector.iter().any(|item| !item.is_finite())
        }) {
            return Err(SurrealError::Record(format!(
                "query embedding must contain exactly {} finite values",
                crate::schema::EMBEDDING_DIMENSION
            )));
        }

        let statement = if query.vector.is_some() {
            HYBRID_RECALL
        } else {
            LEXICAL_RECALL
        };
        let fusion_limit = if query.vector.is_some() {
            pool.saturating_add(128)
        } else {
            pool
        };

        let vector = match &query.vector {
            Some(vector) => {
                let values: Vec<f64> = vector.iter().map(|item| *item as f64).collect();
                value(values)
            }
            None => surrealdb::types::Value::None,
        };

        let fused: Vec<FusedRecallRow> = self
            .engine
            .query_with_at(
                statement,
                vec![
                    ("q", value(query.text.clone())),
                    ("owner", value(query.owner_id.clone())),
                    ("scope", value(query.scope.clone())),
                    ("all_scopes", value(query.all_scopes)),
                    ("limit", value(fusion_limit as i64)),
                    ("pool", value(pool as i64)),
                    ("v", vector),
                ],
                if query.vector.is_some() { 2 } else { 1 },
            )
            .await?;

        let ids: Vec<String> = fused.iter().map(|row| row.id.clone()).collect();
        let records: Vec<MemoryRecord> = if ids.is_empty() {
            Vec::new()
        } else {
            self.engine
                .query_with(
                    "SELECT * FROM memory_item WHERE record_id IN $ids AND owner_id = $owner \
                     AND ($all_scopes OR scope = $scope) AND state = 'active';",
                    vec![
                        ("ids", value(ids.clone())),
                        ("owner", value(query.owner_id.clone())),
                        ("scope", value(query.scope.clone())),
                        ("all_scopes", value(query.all_scopes)),
                    ],
                )
                .await?
        };
        let records: HashMap<String, MemoryRecord> = records
            .into_iter()
            .map(|record| (record.record_id.clone(), record))
            .collect();
        let mut lexical_order: Vec<&FusedRecallRow> =
            fused.iter().filter(|row| row.bm25.is_some()).collect();
        lexical_order.sort_by(|a, b| {
            b.bm25
                .unwrap_or_default()
                .partial_cmp(&a.bm25.unwrap_or_default())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        let lexical_ranks: HashMap<String, usize> = lexical_order
            .iter()
            .enumerate()
            .map(|(index, row)| (row.id.clone(), index + 1))
            .collect();
        let mut vector_order: Vec<&FusedRecallRow> =
            fused.iter().filter(|row| row.distance.is_some()).collect();
        vector_order.sort_by(|a, b| {
            a.distance
                .unwrap_or(f64::INFINITY)
                .partial_cmp(&b.distance.unwrap_or(f64::INFINITY))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        let vector_ranks: HashMap<String, usize> = vector_order
            .iter()
            .enumerate()
            .map(|(index, row)| (row.id.clone(), index + 1))
            .collect();

        let hits: Vec<MemoryHit> = fused
            .iter()
            .take(limit)
            .filter_map(|row| {
                records.get(&row.id).map(|record| MemoryHit {
                    id: record.id.clone(),
                    record_id: record.record_id.clone(),
                    content: record.content.clone(),
                    summary: record.summary.clone(),
                    rrf_score: row.rrf_score,
                    bm25: row.bm25,
                    distance: row.distance,
                    lexical_rank: lexical_ranks.get(&row.id).copied(),
                    vector_rank: vector_ranks.get(&row.id).copied(),
                })
            })
            .collect();

        let duration_us = started.elapsed().as_secs_f64() * 1_000_000.0;
        let strategy = if query.vector.is_some() {
            "hybrid"
        } else {
            "lexical"
        };

        let trace = RecallTrace {
            trace_id: uuid::Uuid::new_v4().to_string(),
            scope: query.scope.clone(),
            owner_id: query.owner_id.clone(),
            query: query.text.clone(),
            strategy: strategy.to_string(),
            tiers: vec![
                "lexical".to_string(),
                if query.vector.is_some() {
                    "vector"
                } else {
                    "none"
                }
                .to_string(),
            ],
            hits: hits.iter().map(|hit| hit.record_id.clone()).collect(),
            candidates: fused.iter().map(|row| row.id.clone()).collect(),
            signals: fused
                .iter()
                .map(|hit| {
                    let mut signal = surrealdb::types::Object::new();
                    signal.insert("id", hit.id.clone());
                    signal.insert(
                        "bm25",
                        hit.bm25.map(value).unwrap_or(surrealdb::types::Value::None),
                    );
                    signal.insert(
                        "distance",
                        hit.distance
                            .map(value)
                            .unwrap_or(surrealdb::types::Value::None),
                    );
                    signal.insert("rrf_score", hit.rrf_score);
                    surrealdb::types::Value::from(signal)
                })
                .collect(),
            duration_us,
            created_at: now(),
        };
        self.write_trace(&trace).await?;

        Ok(RecallResult { hits, trace })
    }

    pub async fn recall_hybrid(
        &self,
        query: &crate::recall::RecallQuery,
    ) -> SurrealResult<Vec<crate::recall::RecallHit>> {
        crate::recall::recall_hybrid(self, query).await
    }

    pub async fn stamp_memory_tenancy(
        &self,
        owner: &str,
        record_id: &str,
        workspace: Option<&str>,
        project: Option<&str>,
    ) -> SurrealResult<()> {
        crate::recall::stamp_memory_tenancy(self, owner, record_id, workspace, project).await
    }

    pub async fn write_trace(&self, trace: &RecallTrace) -> SurrealResult<()> {
        let id = RecordId::new(MEMORY_TRACE_TABLE, trace.trace_id.clone());
        self.engine
            .db()
            .upsert::<Option<RecallTrace>>(id)
            .content(trace.clone())
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot write a retrieval trace: {error}"))
            })?;
        Ok(())
    }

    pub async fn traces(
        &self,
        owner_id: &str,
        scope: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RecallTrace>> {
        self.engine
            .query_with(
                "SELECT * FROM memory_recall_trace \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn forget(&self, owner_id: &str, record_id: &str) -> SurrealResult<bool> {
        let id = Self::record_id(record_id);
        let deleted: Vec<MemoryRecord> = self
            .engine
            .query_with_at(
                "BEGIN TRANSACTION; \
                 DELETE memory_item WHERE id = $id AND owner_id = $owner RETURN BEFORE; \
                 DELETE memory_vector WHERE id = $vector AND owner_id = $owner; \
                 DELETE memory_rel WHERE (in = $id OR out = $id) AND owner_id = $owner; \
                 COMMIT TRANSACTION;",
                vec![
                    ("vector", value(Self::vector_id(record_id))),
                    ("owner", value(owner_id)),
                    ("id", value(id)),
                ],
                1,
            )
            .await?;
        Ok(!deleted.is_empty())
    }

    pub async fn related_scoped(
        &self,
        owner_id: &str,
        scope: &str,
        record_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $from->memory_rel[WHERE owner_id = $owner AND scope = $scope]->memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state = 'active' LIMIT $limit;",
                vec![
                    ("from", value(Self::record_id(record_id))),
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("limit", value(limit.clamp(1, 256) as i64)),
                ],
            )
            .await
    }

    pub async fn link(
        &self,
        from_id: &str,
        to_id: &str,
        kind: &str,
        weight: f64,
    ) -> SurrealResult<()> {
        let from_record = self
            .get(from_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{from_id}` was not found")))?;
        let to_record = self
            .get(to_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{to_id}` was not found")))?;
        if from_record.owner_id != to_record.owner_id || from_record.scope != to_record.scope {
            return Err(SurrealError::Record(
                "memory graph edges must stay within the same owner and scope".to_string(),
            ));
        }
        self.engine
            .execute_with(
                "RELATE $from->memory_rel->$to \
                 SET kind = $kind, weight = $weight, owner_id = $owner, scope = $scope, \
                     created_at = time::now();",
                vec![
                    ("from", value(Self::record_id(from_id))),
                    ("to", value(Self::record_id(to_id))),
                    ("kind", value(kind)),
                    ("weight", value(weight)),
                    ("owner", value(from_record.owner_id)),
                    ("scope", value(from_record.scope)),
                ],
            )
            .await
    }

    async fn link_phoenix_relation(
        &self,
        owner_id: &str,
        row: &crate::MemoryRelationRow,
    ) -> SurrealResult<()> {
        let from = self
            .get_phoenix_row(owner_id, &row.from_id)
            .await?
            .ok_or_else(|| {
                SurrealError::Record("memory relation source is not owned by this principal".into())
            })?;
        let to = self
            .get_phoenix_row(owner_id, &row.to_id)
            .await?
            .ok_or_else(|| {
                SurrealError::Record("memory relation target is not owned by this principal".into())
            })?;
        if from.scope != to.scope {
            return Err(SurrealError::Record(
                "memory graph edges must stay within one scope".into(),
            ));
        }
        let valid_from = row.valid_from.as_deref().map(parse_datetime).transpose()?;
        let valid_to = row.valid_to.as_deref().map(parse_datetime).transpose()?;
        self.engine.execute_with(
            "RELATE $from->$edge->$to SET kind = $kind, weight = $weight, metadata = $metadata, \
             valid_from = $valid_from, valid_to = $valid_to, owner_id = $owner, scope = $scope, \
             created_at = $created_at;",
            vec![
                ("from", value(Self::record_id(&row.from_id))),
                ("edge", value(RecordId::new(MEMORY_RELATION_TABLE, row.id.clone()))),
                ("to", value(Self::record_id(&row.to_id))),
                ("kind", value(row.relation.as_str())),
                ("weight", value(row.weight)),
                ("metadata", value(row.metadata.as_str())),
                ("valid_from", crate::engine::optional(valid_from)),
                ("valid_to", crate::engine::optional(valid_to)),
                ("owner", value(owner_id)),
                ("scope", value(from.scope.as_str())),
                ("created_at", value(parse_datetime(&row.created_at)?)),
            ],
        ).await
    }

    async fn phoenix_relations(
        &self,
        owner_id: &str,
        from_id: &str,
        scope: &str,
        valid_at: Option<&str>,
    ) -> SurrealResult<Vec<crate::MemoryRelationRow>> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct RelationRecord {
            edge_id: String,
            from_id: String,
            to_id: String,
            relation: String,
            weight: f64,
            metadata: String,
            valid_from: Option<Datetime>,
            valid_to: Option<Datetime>,
            created_at: Datetime,
        }
        let valid_at = valid_at.map(parse_datetime).transpose()?;
        let rows: Vec<RelationRecord> = self
            .engine
            .query_with(
                "SELECT id.id() AS edge_id, in.record_id AS from_id, out.record_id AS to_id, \
             kind AS relation, weight, metadata, valid_from, valid_to, created_at \
             FROM memory_rel WHERE in = $from AND owner_id = $owner AND scope = $scope \
             AND ($valid_at = NONE OR ((valid_from = NONE OR valid_from <= $valid_at) \
             AND (valid_to = NONE OR valid_to > $valid_at)));",
                vec![
                    ("from", value(Self::record_id(from_id))),
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("valid_at", crate::engine::optional(valid_at)),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| crate::MemoryRelationRow {
                id: row.edge_id,
                from_id: row.from_id,
                to_id: row.to_id,
                relation: row.relation,
                weight: row.weight,
                metadata: row.metadata,
                valid_from: row.valid_from.map(|value| value.to_string()),
                valid_to: row.valid_to.map(|value| value.to_string()),
                created_at: row.created_at.to_string(),
            })
            .collect())
    }

    pub async fn links(&self, record_id: &str) -> SurrealResult<Vec<MemoryEdge>> {
        self.engine
            .query_with(
                "SELECT in AS in_id, out AS out_id, kind, weight, valid_from, valid_to \
                 FROM $from->memory_rel;",
                vec![("from", value(Self::record_id(record_id)))],
            )
            .await
    }

    pub async fn related(&self, record_id: &str, limit: usize) -> SurrealResult<Vec<MemoryRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $from->memory_rel->memory_item LIMIT $limit;",
                vec![
                    ("from", value(Self::record_id(record_id))),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn supersede(&self, record_id: &str, by: &str) -> SurrealResult<()> {
        let current = self
            .get(record_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{record_id}` was not found")))?;
        let replacement = self.get(by).await?.ok_or_else(|| {
            SurrealError::Record(format!("replacement memory `{by}` was not found"))
        })?;
        if current.owner_id != replacement.owner_id || current.scope != replacement.scope {
            return Err(SurrealError::Record(
                "memory supersession must stay within the same owner and scope".to_string(),
            ));
        }
        self.engine
            .execute_with(
                "UPDATE $id SET state = 'superseded', superseded_by = $by, updated_at = time::now() \
                 WHERE owner_id = $owner AND scope = $scope;",
                vec![
                    ("id", value(Self::record_id(record_id))),
                    ("by", value(by)),
                    ("owner", value(current.owner_id)),
                    ("scope", value(current.scope)),
                ],
            )
            .await
    }

    pub async fn expire(&self, now: &Datetime) -> SurrealResult<usize> {
        let expired: Vec<MemoryRecord> = self
            .engine
            .query_with(
                "UPDATE memory_item SET state = 'expired', updated_at = time::now() \
                 WHERE expires_at != NONE AND expires_at < $now AND state = 'active' RETURN AFTER;",
                vec![("now", value(*now))],
            )
            .await?;
        Ok(expired.len())
    }

    pub async fn overview(
        &self,
        owner_id: &str,
        scope: &str,
    ) -> SurrealResult<BTreeMap<String, i64>> {
        let rows: Vec<TypeCount> = self
            .engine
            .query_with(
                "SELECT memory_type, count() AS total FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope GROUP BY memory_type;",
                vec![("owner", value(owner_id)), ("scope", value(scope))],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.memory_type, row.total))
            .collect())
    }

    pub async fn subscribe(
        &self,
        owner_id: &str,
        scope: &str,
    ) -> SurrealResult<crate::live_hub::LiveSubscription> {
        let mut filter = crate::live_hub::LiveScopeFilter::for_owner(owner_id);
        filter.scope = Some(scope.to_string());
        crate::live_hub::subscribe_table_live(&self.engine, MEMORY_TABLE, filter, 128).await
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct FusedRecallRow {
    id: String,
    rrf_score: f64,
    bm25: Option<f64>,
    distance: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct MemoryBoundary {
    owner_id: String,
    scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct TypeCount {
    memory_type: String,
    total: i64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct MemoryVectorRecord {
    embedding: Vec<f64>,
    embedding_dim: i64,
    embedding_model: Option<String>,
}

fn memory_record_from_row(owner_id: &str, row: &crate::MemoryRow) -> SurrealResult<MemoryRecord> {
    let provenance: Vec<serde_json::Value> = match row.provenance.as_deref() {
        Some(source) => {
            let parsed: serde_json::Value = serde_json::from_str(source).map_err(|error| {
                SurrealError::Record(format!("invalid provenance JSON for {}: {error}", row.id))
            })?;
            match parsed {
                serde_json::Value::Array(values) => values,
                serde_json::Value::Object(map) => {
                    if let Some(serde_json::Value::Array(sources)) = map.get("sources") {
                        sources.clone()
                    } else if map.is_empty() {
                        Vec::new()
                    } else {
                        vec![serde_json::Value::Object(map)]
                    }
                }
                serde_json::Value::Null => Vec::new(),
                _ => {
                    return Err(SurrealError::Record(format!(
                        "provenance for {} must be a JSON object or array",
                        row.id
                    )));
                }
            }
        }
        None => Vec::new(),
    };
    let metadata = row
        .metadata
        .as_deref()
        .map(|source| -> SurrealResult<Option<surrealdb::types::Value>> {
            let parsed: serde_json::Value = serde_json::from_str(source).map_err(|error| {
                SurrealError::Record(format!("invalid metadata JSON for {}: {error}", row.id))
            })?;
            if parsed.is_null() {
                return Ok(None);
            }
            if !parsed.is_object() {
                return Err(SurrealError::Record(format!(
                    "metadata for {} must be a JSON object",
                    row.id
                )));
            }
            Ok(Some(value(parsed)))
        })
        .transpose()?
        .flatten();
    let mut affect = surrealdb::types::Object::new();
    affect.insert("valence", row.affect_valence);
    affect.insert("arousal", row.affect_arousal);
    affect.insert("label", "neutral");
    Ok(MemoryRecord {
        id: SurrealMemoryStore::record_id(&row.id),
        record_id: row.id.clone(),
        memory_type: row.kind.clone(),
        kind: row.kind.clone(),
        scope: row.scope.clone(),
        owner_id: owner_id.to_string(),
        workspace: row.workspace.clone(),
        agent_id: row.agent_id.clone(),
        key: row.memory_key.clone(),
        content: row.content.clone(),
        summary: row.summary.clone(),
        tags: row
            .tags
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_string)
            .collect(),
        source_kind: row.source_kind.clone(),
        source_ref: row.source_ref.clone(),
        confidence: row.confidence,
        salience: row.salience,
        importance: row.importance,
        uncertainty: row.uncertainty,
        affect: surrealdb::types::Value::from(affect),
        state: row.state.as_deref().unwrap_or("active").to_string(),
        provenance: provenance.into_iter().map(value).collect(),
        valid_from: row.valid_from.as_deref().map(parse_datetime).transpose()?,
        valid_to: row.valid_to.as_deref().map(parse_datetime).transpose()?,
        observed_at: row.observed_at.as_deref().map(parse_datetime).transpose()?,
        accessed_at: row.accessed_at.as_deref().map(parse_datetime).transpose()?,
        access_count: row.access_count,
        success_count: row.success_count,
        failure_count: row.failure_count,
        last_reinforced_at: row
            .last_reinforced_at
            .as_deref()
            .map(parse_datetime)
            .transpose()?,
        created_at: parse_datetime(&row.created_at)?,
        updated_at: parse_datetime(&row.updated_at)?,
        expires_at: row.expires_at.as_deref().map(parse_datetime).transpose()?,
        content_hash: row.content_hash.clone(),
        superseded_by: row.superseded_by.clone(),
        metadata,
    })
}

fn memory_row_from_record(record: MemoryRecord) -> SurrealResult<crate::MemoryRow> {
    let kind = if crate::memory_substrate::MemoryRecord::default().memory_type == record.memory_type
    {
        record.kind.clone()
    } else {
        record.memory_type.clone()
    };
    let mut row = crate::MemoryRow::new(record.record_id, kind, record.scope, record.content);
    row.workspace = record.workspace;
    row.agent_id = record.agent_id;
    row.memory_key = record.key;
    row.summary = record.summary;
    row.source_kind = record.source_kind;
    row.source_ref = record.source_ref;
    row.confidence = record.confidence;
    row.salience = record.salience;
    row.importance = record.importance;
    row.uncertainty = record.uncertainty;
    row.tags = record.tags.join(",");
    row.state = Some(record.state);
    row.provenance = Some(
        serde_json::json!({
            "sources": record
                .provenance
                .into_iter()
                .map(surrealdb::types::Value::into_json_value)
                .collect::<Vec<_>>(),
        })
        .to_string(),
    );
    row.valid_from = record.valid_from.map(|value| value.to_string());
    row.valid_to = record.valid_to.map(|value| value.to_string());
    row.observed_at = record.observed_at.map(|value| value.to_string());
    row.accessed_at = record.accessed_at.map(|value| value.to_string());
    row.access_count = record.access_count;
    row.success_count = record.success_count;
    row.failure_count = record.failure_count;
    row.last_reinforced_at = record.last_reinforced_at.map(|value| value.to_string());
    row.created_at = record.created_at.to_string();
    row.updated_at = record.updated_at.to_string();
    row.expires_at = record.expires_at.map(|value| value.to_string());
    row.content_hash = record.content_hash;
    row.superseded_by = record.superseded_by;
    let affect = record.affect.into_json_value();
    row.affect_valence = affect
        .get("valence")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or_default();
    row.affect_arousal = affect
        .get("arousal")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or_default();
    row.metadata = record
        .metadata
        .map(|metadata| metadata.into_json_value().to_string());
    Ok(row)
}

fn embedding_from_bytes(bytes: &[u8], dimension: i64) -> SurrealResult<Vec<f32>> {
    let dimension = usize::try_from(dimension)
        .map_err(|_| SurrealError::Record("embedding dimension cannot be negative".into()))?;
    if dimension != crate::schema::EMBEDDING_DIMENSION || bytes.len() != dimension * 4 {
        return Err(SurrealError::Record(format!(
            "embedding must contain {} finite f32 values",
            crate::schema::EMBEDDING_DIMENSION
        )));
    }
    let vector = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect::<Vec<_>>();
    if vector.iter().any(|value| !value.is_finite()) {
        return Err(SurrealError::Record(
            "embedding values must be finite".into(),
        ));
    }
    Ok(vector)
}

const LEXICAL_RECALL: &str = r#"
LET $lexical = (
    SELECT record_id AS id, search::score(0) AS bm25
    FROM memory_item
    WHERE owner_id = $owner AND ($all_scopes OR scope = $scope) AND state = 'active' AND search_text @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
RETURN search::rrf([$lexical], $limit, 60);
"#;

const HYBRID_RECALL: &str = r#"
LET $lexical = (
    SELECT record_id AS id, search::score(0) AS bm25
    FROM memory_item
    WHERE owner_id = $owner AND ($all_scopes OR scope = $scope) AND state = 'active' AND search_text @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
LET $vector = (
    SELECT record_id AS id, vector::distance::knn() AS distance
    FROM memory_vector
    WHERE owner_id = $owner AND ($all_scopes OR scope = $scope) AND embedding <|128,256|> $v
    ORDER BY distance
    LIMIT $pool
);
RETURN search::rrf([$lexical, $vector], $limit, 60);
"#;

fn now() -> Datetime {
    Datetime::now()
}

fn is_transaction_conflict(error: &SurrealError) -> bool {
    let message = match error {
        SurrealError::Query(message) | SurrealError::Transaction(message) => message,
        _ => return false,
    };
    let message = message.to_ascii_lowercase();
    message.contains("transaction conflict") || message.contains("-32009")
}

fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    crate::repositories::common::parse_datetime(value)
}

/// Exact row count for one owner/scope in a tier table.
///
/// `table` is always a fixed tier table literal from the caller, never input.
async fn count_scope_rows(
    engine: &SurrealEngine,
    table: &str,
    owner: &str,
    scope: &str,
) -> SurrealResult<usize> {
    #[derive(Debug, Deserialize, SurrealValue)]
    struct TotalRow {
        total: i64,
    }
    let rows: Vec<TotalRow> = engine
        .query_with(
            &format!(
                "SELECT count() AS total FROM {table} \
                 WHERE owner_id = $owner AND scope = $scope GROUP ALL;"
            ),
            vec![("owner", value(owner)), ("scope", value(scope))],
        )
        .await?;
    Ok(rows.first().map_or(0, |row| row.total.max(0) as usize))
}

fn consolidation_row(record: ConsolidationRecord) -> crate::ConsolidationProposalRow {
    crate::ConsolidationProposalRow {
        id: record.proposal_id,
        scope: record.scope,
        plan: record.plan,
        status: record.status,
        note: record.note,
        created_at: record.created_at.to_string(),
        applied_at: record.applied_at.map(|time| time.to_string()),
    }
}

fn conflict_row(record: ConflictRecord) -> crate::MemoryConflictRow {
    crate::MemoryConflictRow {
        id: record.conflict_id,
        scope: record.scope,
        subject: record.subject,
        predicate: record.predicate,
        record_a: record.record_a,
        record_b: record.record_b,
        detail: record.detail,
        status: record.status,
        resolution: record.resolution,
        created_at: record.created_at.to_string(),
        resolved_at: record.resolved_at.map(|time| time.to_string()),
    }
}

impl SurrealMemoryStore {
    /// Rows per keyset page when a list method drains its whole result.
    const LIST_PAGE_SIZE: usize = 500;

    /// One bounded keyset page of `base` rows ordered by `key_column`.
    ///
    /// `base` is a complete SELECT with its WHERE clause; the cursor and the
    /// LIMIT are appended here, so no single statement is unbounded. `key`
    /// reads the page key back out of a row.
    async fn memory_page<T, F>(
        &self,
        base: &str,
        key_column: &str,
        bindings: &[crate::engine::Param],
        cursor: Option<&str>,
        limit: usize,
        key: F,
    ) -> SurrealResult<(Vec<T>, Option<String>)>
    where
        T: SurrealValue,
        F: Fn(&T) -> &str,
    {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement = String::from(base);
        let mut page_bindings = bindings.to_vec();
        if let Some(cursor) = cursor {
            statement.push_str(" AND ");
            statement.push_str(key_column);
            statement.push_str(" > $cursor");
            page_bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY ");
        statement.push_str(key_column);
        statement.push_str(" ASC LIMIT ");
        statement.push_str(&fetch.to_string());
        statement.push(';');
        let mut page: Vec<T> = self.engine.query_with(&statement, page_bindings).await?;
        let next = if page.len() > limit {
            page.truncate(limit);
            page.last().map(|row| key(row).to_owned())
        } else {
            None
        };
        Ok((page, next))
    }
}

#[async_trait]
impl crate::MemoryRepository for SurrealMemoryStore {
    fn memory_substrate(&self) -> Option<crate::memory_substrate::MemorySubstrate> {
        Some(self.substrate())
    }

    fn repository_owner_id(&self) -> Option<&str> {
        self.repository_owner.as_deref()
    }

    async fn forget_substrate_record(&self, record_id: &str) -> phoenix_core::Result<Option<bool>> {
        let owner = self.repository_owner()?;
        let forgotten = self.substrate().forget(owner, record_id).await?;
        Ok(Some(forgotten))
    }

    async fn trace_substrate_recall(
        &self,
        record_id: &str,
        session: Option<&str>,
        query: &str,
        rank: usize,
    ) -> phoenix_core::Result<bool> {
        let owner = self.repository_owner()?;
        self.substrate()
            .trace_recall(owner, record_id, session, query, rank)
            .await?;
        Ok(true)
    }

    async fn remember_substrate_record(
        &self,
        request: &crate::memory_substrate::RememberRequest,
    ) -> phoenix_core::Result<String> {
        let owner = self.repository_owner()?;
        if !request.owner.trim().is_empty() && request.owner.trim() != owner {
            return Err(phoenix_core::PhoenixError::Config(
                "memory record owner does not match the repository scope".into(),
            ));
        }
        let mut scoped = request.clone();
        scoped.owner = owner.to_string();
        self.substrate().remember(&scoped).await.map_err(Into::into)
    }

    async fn replace_working_context_record(
        &self,
        thread_id: &str,
        request: &crate::memory_substrate::RememberRequest,
    ) -> phoenix_core::Result<String> {
        let owner = self.repository_owner()?;
        if !request.owner.trim().is_empty() && request.owner.trim() != owner {
            return Err(phoenix_core::PhoenixError::Config(
                "working context owner does not match the repository scope".into(),
            ));
        }
        let mut scoped = request.clone();
        scoped.owner = owner.to_string();
        self.substrate()
            .replace_working_context(owner, thread_id, &scoped)
            .await
            .map_err(Into::into)
    }

    async fn recall_substrate_records(
        &self,
        query: &crate::memory_substrate::RecallQuery,
    ) -> phoenix_core::Result<Option<Vec<crate::memory_substrate::RecallHit>>> {
        let owner = self.repository_owner()?;
        let mut scoped = query.clone();
        scoped.owner = owner.to_string();
        self.substrate()
            .recall_hybrid(&scoped)
            .await
            .map(Some)
            .map_err(Into::into)
    }

    async fn get_substrate_record(
        &self,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::memory_substrate::MemoryRecord>> {
        Ok(self
            .substrate()
            .get_record(self.repository_owner()?, record_id)
            .await?)
    }

    async fn list_substrate_records(
        &self,
        workspace: Option<&str>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Option<Vec<crate::memory_substrate::MemoryRecord>>> {
        Ok(Some(
            self.substrate()
                .list_records_for_service(self.repository_owner()?, workspace, state, limit)
                .await?,
        ))
    }

    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn crate::MemoryRepository> {
        let mut scoped = self.clone();
        scoped.repository_owner = Some(owner_id.to_string());
        std::sync::Arc::new(scoped)
    }

    async fn insert_memory_record(
        &self,
        row: &crate::MemoryRow,
        _index_body: &str,
    ) -> phoenix_core::Result<()> {
        self.substrate()
            .remember_compat_row(self.repository_owner()?, row)
            .await?;
        let vector = match (&row.embedding, row.embedding_dim) {
            (Some(bytes), Some(dimension)) => Some(embedding_from_bytes(bytes, dimension)?),
            (None, None) => None,
            _ => {
                return Err(phoenix_core::PhoenixError::Storage(format!(
                    "memory {} has an incomplete embedding and dimension pair",
                    row.id
                )))
            }
        };
        if let Some(vector) = vector {
            self.set_embedding(
                &row.id,
                self.repository_owner()?,
                &row.scope,
                &vector,
                row.embedding_model.as_deref(),
                row.content_hash.as_deref(),
            )
            .await?;
        }
        Ok(())
    }

    async fn list_memory_records(
        &self,
        filter: &crate::MemoryRecordFilter,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        Ok(self
            .list_phoenix_rows(self.repository_owner()?, filter, limit)
            .await?)
    }

    async fn count_memory_records_by_kind(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct CountRow {
            kind: String,
            total: i64,
        }
        let rows: Vec<CountRow> = self
            .engine
            .query_with(
                "SELECT memory_type AS kind, count() AS total FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
                 GROUP BY memory_type;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.kind, row.total.max(0) as usize))
            .collect())
    }

    async fn count_memory_records(&self, kind: &str, scope: &str) -> phoenix_core::Result<usize> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct CountRow {
            total: i64,
        }
        let rows: Vec<CountRow> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND memory_type = $kind \
                   AND state = 'active' GROUP ALL;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("kind", value(kind)),
                ],
            )
            .await?;
        Ok(rows.first().map_or(0, |row| row.total.max(0) as usize))
    }

    async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        let records: Vec<MemoryRecord> = self
            .engine
            .query_with(
                "SELECT * FROM memory_item WHERE owner_id = $owner AND scope = $scope \
             AND memory_type = $kind AND state = 'active' \
             ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("kind", value(kind)),
                    ("limit", value(limit.clamp(1, 2_000) as i64)),
                ],
            )
            .await?;
        records
            .into_iter()
            .map(memory_row_from_record)
            .collect::<SurrealResult<Vec<_>>>()
            .map_err(Into::into)
    }

    async fn update_memory_record(
        &self,
        id: &str,
        patch: &crate::MemoryRecordPatch,
    ) -> phoenix_core::Result<bool> {
        let owner = self.repository_owner()?;
        let mut sets = vec!["updated_at = time::now()".to_string()];
        let mut params = vec![("id", value(Self::record_id(id))), ("owner", value(owner))];
        if let Some(content) = &patch.content {
            sets.push("content = $content".to_string());
            params.push(("content", value(content.clone())));
        }
        if let Some(summary) = &patch.summary {
            sets.push("summary = $summary".to_string());
            params.push(("summary", value(summary.clone())));
        }
        if let Some(confidence) = patch.confidence {
            sets.push("confidence = $confidence".to_string());
            params.push(("confidence", value(confidence.clamp(0.0, 1.0))));
        }
        if let Some(salience) = patch.salience {
            sets.push("salience = $salience".to_string());
            params.push(("salience", value(salience.clamp(0.0, 1.0))));
        }
        if let Some(importance) = patch.importance {
            sets.push("importance = $importance".to_string());
            params.push(("importance", value(importance.clamp(0.0, 1.0))));
        }
        if let Some(uncertainty) = patch.uncertainty {
            sets.push("uncertainty = $uncertainty".to_string());
            params.push(("uncertainty", value(uncertainty.clamp(0.0, 1.0))));
        }
        if let Some(state) = &patch.state {
            sets.push("state = $state".to_string());
            params.push(("state", value(state.clone())));
        }
        if let Some(expires_at) = &patch.expires_at {
            sets.push("expires_at = $expires_at".to_string());
            params.push(("expires_at", value(parse_datetime(expires_at)?)));
        }
        if let Some(valid_from) = &patch.valid_from {
            sets.push("valid_from = $valid_from".to_string());
            params.push(("valid_from", value(parse_datetime(valid_from)?)));
        }
        if let Some(valid_to) = &patch.valid_to {
            sets.push("valid_to = $valid_to".to_string());
            params.push(("valid_to", value(parse_datetime(valid_to)?)));
        }
        if let Some(valence) = patch.affect_valence {
            sets.push("affect.valence = $affect_valence".to_string());
            params.push(("affect_valence", value(valence.clamp(-1.0, 1.0))));
        }
        if let Some(arousal) = patch.affect_arousal {
            sets.push("affect.arousal = $affect_arousal".to_string());
            params.push(("affect_arousal", value(arousal.clamp(0.0, 1.0))));
        }
        let statement = format!(
            "UPDATE memory_item SET {} WHERE id = $id AND owner_id = $owner RETURN AFTER;",
            sets.join(", ")
        );
        let updated: Vec<MemoryRecord> = self.engine.query_with(&statement, params).await?;
        Ok(!updated.is_empty())
    }

    async fn reinforce_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        let owner = self.repository_owner()?;
        let updated: Vec<MemoryRecord> = self.engine.query_with(
            "UPDATE memory_item SET last_reinforced_at = time::now(), accessed_at = time::now(), \
             access_count += 1, importance = math::min([1.0, importance + 0.05]), \
             updated_at = time::now() WHERE id = $id AND owner_id = $owner RETURN AFTER;",
            vec![
                ("id", value(Self::record_id(id))),
                ("owner", value(owner)),
            ],
        ).await?;
        Ok(!updated.is_empty())
    }

    async fn record_procedure_outcome(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        let owner = self.repository_owner()?;
        let updated: Vec<MemoryRecord> = self
            .engine
            .query_with(
                "UPDATE memory_item SET success_count += $success, failure_count += $failure, \
             confidence = math::clamp(confidence + $delta, 0.0, 1.0), \
             last_reinforced_at = time::now(), accessed_at = time::now(), access_count += 1, \
             updated_at = time::now() WHERE id = $id AND owner_id = $owner \
             AND memory_type = 'procedural' RETURN AFTER;",
                vec![
                    ("id", value(Self::record_id(id))),
                    ("owner", value(owner)),
                    ("success", value(i64::from(success))),
                    ("failure", value(i64::from(!success))),
                    ("delta", value(if success { 0.05 } else { -0.1 })),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    async fn supersede_memory_record(
        &self,
        id: &str,
        superseded_by: &str,
    ) -> phoenix_core::Result<bool> {
        let owner = self.repository_owner()?;
        let Some(current) = self.get_phoenix_row(owner, id).await? else {
            return Ok(false);
        };
        let Some(replacement) = self.get_phoenix_row(owner, superseded_by).await? else {
            return Err(phoenix_core::PhoenixError::Storage(
                "superseding memory record is not owned by this principal".into(),
            ));
        };
        if current.scope != replacement.scope {
            return Err(phoenix_core::PhoenixError::Storage(
                "superseding memory record must be in the same scope".into(),
            ));
        }
        let changed: Vec<MemoryRecord> = self.engine.query_with(
            "UPDATE memory_item SET state = 'superseded', superseded_by = $by, updated_at = time::now() \
             WHERE id = $id AND owner_id = $owner RETURN AFTER;",
            vec![("id", value(Self::record_id(id))), ("by", value(superseded_by)), ("owner", value(owner))],
        ).await?;
        Ok(!changed.is_empty())
    }

    async fn touch_memory_record(&self, id: &str) -> phoenix_core::Result<()> {
        let owner = self.repository_owner()?;
        let _: Vec<MemoryRecord> = self
            .engine
            .query_with(
                "UPDATE memory_item SET accessed_at = time::now(), access_count += 1, \
             updated_at = time::now() WHERE id = $id AND owner_id = $owner RETURN AFTER;",
                vec![("id", value(Self::record_id(id))), ("owner", value(owner))],
            )
            .await?;
        Ok(())
    }

    async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> phoenix_core::Result<()> {
        let owner = self.repository_owner()?;
        let row = self.get_phoenix_row(owner, id).await?.ok_or_else(|| {
            phoenix_core::PhoenixError::Storage(
                "memory record does not exist for this owner".into(),
            )
        })?;
        self.set_embedding(
            id,
            owner,
            &row.scope,
            embedding,
            Some(model),
            row.content_hash.as_deref(),
        )
        .await?;
        Ok(())
    }

    async fn insert_memory_relation(
        &self,
        row: &crate::MemoryRelationRow,
    ) -> phoenix_core::Result<()> {
        self.link_phoenix_relation(self.repository_owner()?, row)
            .await?;
        Ok(())
    }

    async fn list_memory_relations(
        &self,
        from_id: &str,
    ) -> phoenix_core::Result<Vec<crate::MemoryRelationRow>> {
        self.list_memory_relations_at(from_id, None).await
    }

    async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::MemoryRelationRow>> {
        let owner = self.repository_owner()?;
        let Some(source) = self.get_phoenix_row(owner, from_id).await? else {
            return Ok(Vec::new());
        };
        Ok(self
            .phoenix_relations(owner, from_id, &source.scope, valid_at)
            .await?)
    }

    async fn upsert_memory_preference(
        &self,
        row: &crate::MemoryPreferenceRow,
    ) -> phoenix_core::Result<()> {
        let owner = self.repository_owner()?;
        let existing: Vec<PreferenceRecord> = self
            .engine
            .query_with(
                "SELECT * FROM memory_preference WHERE owner_id = $owner AND scope = $scope \
             AND subject = $subject AND key = $key LIMIT 1;",
                vec![
                    ("owner", value(owner)),
                    ("scope", value(row.scope.as_str())),
                    ("subject", value(row.subject.as_str())),
                    ("key", value(row.key.as_str())),
                ],
            )
            .await?;
        let preference_id = existing
            .first()
            .map(|item| item.preference_id.as_str())
            .unwrap_or(&row.id);
        let record = PreferenceRecord {
            id: RecordId::new("memory_preference", preference_id),
            preference_id: preference_id.to_string(),
            owner_id: owner.to_string(),
            scope: row.scope.clone(),
            subject: row.subject.clone(),
            key: row.key.clone(),
            value: row.value.clone(),
            category: row.category.clone(),
            sensitivity: row.sensitivity.clone(),
            consent: row.consent.clone(),
            confidence: row.confidence.clamp(0.0, 1.0),
            source_kind: row.source_kind.clone(),
            source_ref: row.source_ref.clone(),
            created_at: parse_datetime(&row.created_at)?,
            updated_at: parse_datetime(&row.updated_at)?,
            expires_at: row.expires_at.as_deref().map(parse_datetime).transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<PreferenceRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot upsert a preference: {error}"))
            })?;
        Ok(())
    }

    async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::MemoryPreferenceRow>> {
        let records: Vec<PreferenceRecord> = self
            .engine
            .query_with(
                "SELECT * FROM memory_preference WHERE owner_id = $owner AND scope = $scope \
             AND ($subject = NONE OR subject = $subject) ORDER BY subject, key;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("subject", crate::engine::optional(subject)),
                ],
            )
            .await?;
        Ok(records
            .into_iter()
            .map(|record| crate::MemoryPreferenceRow {
                id: record.preference_id,
                scope: record.scope,
                subject: record.subject,
                key: record.key,
                value: record.value,
                category: record.category,
                sensitivity: record.sensitivity,
                consent: record.consent,
                confidence: record.confidence,
                source_kind: record.source_kind,
                source_ref: record.source_ref,
                created_at: record.created_at.to_string(),
                updated_at: record.updated_at.to_string(),
                expires_at: record.expires_at.map(|date| date.to_string()),
            })
            .collect())
    }

    async fn delete_memory_preference(&self, id: &str) -> phoenix_core::Result<bool> {
        let deleted: Vec<PreferenceRecord> = self.engine.query_with(
            "DELETE memory_preference WHERE preference_id = $id AND owner_id = $owner RETURN BEFORE;",
            vec![("id", value(id)), ("owner", value(self.repository_owner()?))],
        ).await?;
        Ok(!deleted.is_empty())
    }

    async fn insert_memory_summary(
        &self,
        row: &crate::MemorySummaryRow,
    ) -> phoenix_core::Result<()> {
        let record = SummaryRecord {
            id: RecordId::new("memory_summary", row.id.clone()),
            summary_id: row.id.clone(),
            owner_id: self.repository_owner()?.to_string(),
            scope: row.scope.clone(),
            thread_id: row.thread_id.clone(),
            kind: row.kind.clone(),
            content: row.content.clone(),
            covers_from: row.covers_from.clone(),
            covers_to: row.covers_to.clone(),
            message_count: row.message_count,
            source_ids: serde_json::from_str(&row.source_ids).unwrap_or_default(),
            created_at: parse_datetime(&row.created_at)?,
        };
        self.engine
            .db()
            .upsert::<Option<SummaryRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store a memory summary: {error}"))
            })?;
        Ok(())
    }

    async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemorySummaryRow>> {
        let records: Vec<SummaryRecord> = self
            .engine
            .query_with(
                "SELECT * FROM memory_summary WHERE owner_id = $owner AND scope = $scope \
             AND ($thread = NONE OR thread_id = $thread) ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("thread", crate::engine::optional(thread_id)),
                    ("limit", value(limit.clamp(1, 2_000) as i64)),
                ],
            )
            .await?;
        Ok(records
            .into_iter()
            .map(|record| crate::MemorySummaryRow {
                id: record.summary_id,
                scope: record.scope,
                thread_id: record.thread_id,
                kind: record.kind,
                content: record.content,
                covers_from: record.covers_from,
                covers_to: record.covers_to,
                message_count: record.message_count,
                source_ids: serde_json::to_string(&record.source_ids)
                    .unwrap_or_else(|_| "[]".into()),
                created_at: record.created_at.to_string(),
            })
            .collect())
    }

    async fn insert_memory_conflict(
        &self,
        row: &crate::MemoryConflictRow,
    ) -> phoenix_core::Result<()> {
        self.insert_memory_conflict(self.repository_owner()?, row)
            .await?;
        Ok(())
    }

    async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryConflictRow>> {
        Ok(self
            .list_memory_conflicts(self.repository_owner()?, scope, status, limit)
            .await?)
    }

    async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> phoenix_core::Result<bool> {
        Ok(self
            .resolve_memory_conflict(self.repository_owner()?, id, status, resolution)
            .await?)
    }

    async fn insert_consolidation_proposal(
        &self,
        row: &crate::ConsolidationProposalRow,
    ) -> phoenix_core::Result<()> {
        self.insert_consolidation_proposal(self.repository_owner()?, row)
            .await?;
        Ok(())
    }

    async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::ConsolidationProposalRow>> {
        Ok(self
            .get_consolidation_proposal(self.repository_owner()?, id)
            .await?)
    }

    async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ConsolidationProposalRow>> {
        Ok(self
            .list_consolidation_proposals(self.repository_owner()?, scope, status, limit)
            .await?)
    }

    async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        Ok(self
            .resolve_consolidation_proposal(self.repository_owner()?, id, status, note)
            .await?)
    }

    async fn insert_belief(&self, row: &crate::BeliefRow) -> phoenix_core::Result<()> {
        let owner = self.repository_owner()?;
        let record = BeliefRecord {
            id: RecordId::new("memory_belief", row.id.clone()),
            belief_id: row.id.clone(),
            owner_id: owner.to_string(),
            scope: row.scope.clone(),
            agent_id: row.agent_id.clone(),
            proposition: row.proposition.clone(),
            subject: row.subject.clone(),
            confidence: row.confidence.clamp(0.0, 1.0),
            status: row.status.clone(),
            evidence: row.evidence.clone(),
            contra_evidence: row.contra_evidence.clone(),
            reason: row.reason.clone(),
            created_at: parse_datetime(&row.created_at)?,
            updated_at: parse_datetime(&row.updated_at)?,
            revised_at: row.revised_at.as_deref().map(parse_datetime).transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<BeliefRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| SurrealError::Record(format!("cannot store belief: {error}")))?;
        Ok(())
    }

    async fn get_belief(&self, id: &str) -> phoenix_core::Result<Option<crate::BeliefRow>> {
        let rows: Vec<BeliefRecord> = self
            .engine
            .query_with(
                "SELECT * FROM memory_belief WHERE belief_id = $id AND owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(id)),
                    ("owner", value(self.repository_owner()?)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next().map(belief_row))
    }

    async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BeliefRow>> {
        let rows: Vec<BeliefRecord> = self.engine.query_with(
            "SELECT * FROM memory_belief WHERE owner_id = $owner AND scope = $scope AND ($subject = NONE OR subject = $subject) ORDER BY confidence DESC, updated_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("scope", value(scope)),
                ("subject", optional(subject)), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await?;
        Ok(rows.into_iter().map(belief_row).collect())
    }

    async fn list_all_beliefs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::BeliefRow>> {
        let rows: Vec<BeliefRecord> = self.engine.query_with(
            "SELECT * FROM memory_belief WHERE owner_id = $owner ORDER BY confidence DESC, updated_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await?;
        Ok(rows.into_iter().map(belief_row).collect())
    }

    async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        let rows: Vec<BeliefRecord> = self.engine.query_with(
            "UPDATE memory_belief SET confidence = $confidence, status = $status, evidence = $evidence, contra_evidence = $contra, revised_at = time::now(), updated_at = time::now() WHERE belief_id = $id AND owner_id = $owner RETURN AFTER;",
            vec![("id", value(id)), ("owner", value(self.repository_owner()?)),
                ("confidence", value(confidence.clamp(0.0, 1.0))), ("status", value(status)),
                ("evidence", value(evidence.to_vec())), ("contra", value(contra_evidence.to_vec()))],
        ).await?;
        if reason.is_some() {
            self.engine.query_with::<BeliefRecord>(
                "UPDATE memory_belief SET reason = $reason WHERE belief_id = $id AND owner_id = $owner;",
                vec![("reason", optional(reason)), ("id", value(id)), ("owner", value(self.repository_owner()?))],
            ).await?;
        }
        Ok(!rows.is_empty())
    }

    async fn insert_experience(&self, row: &crate::ExperienceRow) -> phoenix_core::Result<()> {
        let record = ExperienceRecord {
            id: RecordId::new("memory_experience", row.id.clone()),
            experience_id: row.id.clone(),
            owner_id: self.repository_owner()?.to_string(),
            scope: row.scope.clone(),
            situation: row.situation.clone(),
            action: row.action.clone(),
            outcome: row.outcome.clone(),
            evidence: row.evidence.clone(),
            success_count: row.success_count,
            failure_count: row.failure_count,
            min_evidence: row.min_evidence,
            enabled: row.enabled,
            created_at: parse_datetime(&row.created_at)?,
            updated_at: parse_datetime(&row.updated_at)?,
            last_used_at: row
                .last_used_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<ExperienceRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| SurrealError::Record(format!("cannot store experience: {error}")))?;
        Ok(())
    }

    async fn list_experiences(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ExperienceRow>> {
        let rows: Vec<ExperienceRecord> = self.engine.query_with(
            "SELECT * FROM memory_experience WHERE owner_id = $owner AND scope = $scope ORDER BY success_count DESC, updated_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("scope", value(scope)),
                ("limit", value(limit.clamp(1, 500) as i64))],
        ).await?;
        Ok(rows.into_iter().map(experience_row).collect())
    }

    async fn list_all_experiences(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ExperienceRow>> {
        let rows: Vec<ExperienceRecord> = self.engine.query_with(
            "SELECT * FROM memory_experience WHERE owner_id = $owner ORDER BY success_count DESC, updated_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await?;
        Ok(rows.into_iter().map(experience_row).collect())
    }

    async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        let rows: Vec<ExperienceRecord> = self.engine.query_with(
            "UPDATE memory_experience SET success_count = success_count + $success, failure_count = failure_count + $failure, evidence = IF $evidence = NONE THEN evidence ELSE array::append(evidence, $evidence) END, last_used_at = time::now(), updated_at = time::now() WHERE experience_id = $id AND owner_id = $owner RETURN AFTER;",
            vec![("id", value(id)), ("owner", value(self.repository_owner()?)),
                ("success", value(i64::from(success))), ("failure", value(i64::from(!success))),
                ("evidence", optional(evidence))],
        ).await?;
        Ok(!rows.is_empty())
    }

    async fn retire_weak_experiences(&self, scope: &str) -> phoenix_core::Result<usize> {
        let rows: Vec<ExperienceRecord> = self.engine.query_with(
            "UPDATE memory_experience SET enabled = false, updated_at = time::now() WHERE owner_id = $owner AND scope = $scope AND enabled = true AND success_count < min_evidence AND failure_count > success_count RETURN AFTER;",
            vec![("owner", value(self.repository_owner()?)), ("scope", value(scope))],
        ).await?;
        Ok(rows.len())
    }

    async fn list_procedural(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::ProceduralRow>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT * FROM memory_procedural WHERE owner_id = $owner AND scope = $scope",
                    "record_id",
                    &[
                        ("owner", value(self.repository_owner()?)),
                        ("scope", value(scope)),
                    ],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &ProceduralRecord| row.record_id.as_str(),
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            b.success_count
                .cmp(&a.success_count)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        Ok(rows.into_iter().map(procedural_row).collect())
    }

    async fn list_episodic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::EpisodicRow>> {
        let rows: Vec<EpisodicRecord> = self.engine.query_with(
            "SELECT * FROM memory_episodic WHERE owner_id = $owner AND scope = $scope AND (expires_at = NONE OR expires_at > time::now()) ORDER BY created_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("scope", value(scope)),
                ("limit", value(limit.clamp(1, EPISODIC_READ_LIMIT) as i64))],
        ).await?;
        Ok(rows.into_iter().map(episodic_row).collect())
    }

    async fn insert_episodic(&self, row: &crate::EpisodicRow) -> phoenix_core::Result<()> {
        let record = EpisodicRecord {
            record_id: row.id.clone(),
            owner_id: self.repository_owner()?.to_string(),
            scope: row.scope.clone(),
            trace: row.trace.clone(),
            content: row.content.clone(),
            outcome: row.outcome.clone(),
            strength: row.strength.clamp(0.0, 1.0),
            sources: row.sources.clone(),
            created_at: parse_datetime(&row.created_at)?,
            expires_at: row.expires_at.as_deref().map(parse_datetime).transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<EpisodicRecord>>(RecordId::new("memory_episodic", row.id.as_str()))
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store episodic memory: {error}"))
            })?;
        Ok(())
    }

    async fn delete_episodic(&self, id: &str) -> phoenix_core::Result<bool> {
        let rows: Vec<EpisodicRecord> = self
            .engine
            .query_with(
                "DELETE memory_episodic WHERE id = $id AND owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", value(RecordId::new("memory_episodic", id))),
                    ("owner", value(self.repository_owner()?)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    async fn insert_semantic(&self, row: &crate::SemanticRow) -> phoenix_core::Result<()> {
        let record = SemanticRecord {
            id: RecordId::new("memory_semantic", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.repository_owner()?.to_string(),
            scope: row.scope.clone(),
            subject: row.subject.clone(),
            predicate: row.predicate.clone(),
            object: row.object.clone(),
            content: row.content.clone(),
            state: row.state.clone(),
            confidence: row.confidence.clamp(0.0, 1.0),
            sources: row.sources.clone(),
            created_at: parse_datetime(&row.created_at)?,
            updated_at: row.updated_at.as_deref().map(parse_datetime).transpose()?,
            superseded_by: row.superseded_by.clone(),
        };
        self.engine
            .db()
            .upsert::<Option<SemanticRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store semantic memory: {error}"))
            })?;
        Ok(())
    }

    async fn list_semantic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SemanticRow>> {
        let rows: Vec<SemanticRecord> = self.engine.query_with(
            "SELECT * FROM memory_semantic WHERE owner_id = $owner AND scope = $scope ORDER BY created_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("scope", value(scope)), ("limit", value(limit.clamp(1, 2_000) as i64))],
        ).await?;
        Ok(rows.into_iter().map(semantic_row).collect())
    }

    async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> phoenix_core::Result<bool> {
        let owner = self.repository_owner()?;
        let id = RecordId::new("memory_semantic", id);
        let rows: Vec<SemanticRecord> = self.engine.query_with(
            "UPDATE memory_semantic SET state = $state, updated_at = time::now() WHERE id = $id AND owner_id = $owner RETURN AFTER;",
            vec![("state", value(state)), ("id", value(id.clone())), ("owner", value(owner))],
        ).await?;
        if rows.is_empty() {
            return Ok(false);
        }
        if let Some(confidence) = confidence {
            self.engine.query_with::<SemanticRecord>(
                "UPDATE memory_semantic SET confidence = $confidence WHERE id = $id AND owner_id = $owner;",
                vec![("confidence", value(confidence.clamp(0.0, 1.0))), ("id", value(id)), ("owner", value(owner))],
            ).await?;
        }
        Ok(true)
    }

    async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[crate::SemanticConflictRow],
    ) -> phoenix_core::Result<()> {
        if updates.is_empty() && conflicts.is_empty() {
            return Ok(());
        }
        if conflicts.iter().any(|conflict| {
            conflict.scope != scope
                || !matches!(conflict.outcome.as_str(), "superseded" | "contested")
        }) {
            return Err(SurrealError::Record(
                "semantic conflict evidence scope or outcome is invalid".into(),
            )
            .into());
        }
        let changes: Vec<SemanticStateChange> = updates
            .iter()
            .map(
                |(id, expected_state, state, superseded_by)| SemanticStateChange {
                    id: id.clone(),
                    expected_state: expected_state.clone(),
                    state: state.clone(),
                    superseded_by: superseded_by.clone(),
                },
            )
            .collect();
        let owner = self.repository_owner()?.to_string();
        let owner_hash = hex::encode(Sha256::digest(owner.as_bytes()));
        let mut evidence = Vec::with_capacity(conflicts.len());
        for conflict in conflicts {
            evidence.push(SemanticConflictEvidence {
                id: RecordId::new(
                    "semantic_memory_conflict",
                    format!("{owner_hash}_{}", conflict.id),
                ),
                evidence_id: conflict.id.clone(),
                owner_id: owner.clone(),
                scope: conflict.scope.clone(),
                subject: conflict.subject.clone(),
                predicate: conflict.predicate.clone(),
                record_a: conflict.record_a.clone(),
                record_b: conflict.record_b.clone(),
                detail: conflict.detail.clone(),
                outcome: conflict.outcome.clone(),
                created_at: parse_datetime(&conflict.created_at)?,
            });
        }
        const RECONCILE_TRANSACTION: &str = "BEGIN TRANSACTION; FOR $change IN $changes { LET $updated = UPDATE memory_semantic SET state = $change.state, superseded_by = $change.superseded_by, updated_at = time::now() WHERE owner_id = $owner AND scope = $scope AND record_id = $change.id AND state = $change.expected_state RETURN AFTER; IF array::len($updated) = 0 { THROW 'semantic memory changed during reconciliation'; }; }; FOR $evidence_row IN $evidence { LET $existing = SELECT * FROM semantic_memory_conflict WHERE owner_id = $owner AND evidence_id = $evidence_row.evidence_id; IF array::len($existing) = 0 { CREATE $evidence_row.id CONTENT { evidence_id: $evidence_row.evidence_id, owner_id: $owner, scope: $evidence_row.scope, subject: $evidence_row.subject, predicate: $evidence_row.predicate, record_a: $evidence_row.record_a, record_b: $evidence_row.record_b, detail: $evidence_row.detail, outcome: $evidence_row.outcome, created_at: $evidence_row.created_at }; }; }; COMMIT TRANSACTION;";
        let mut attempt = 0;
        loop {
            match self
                .engine
                .execute_with(
                    RECONCILE_TRANSACTION,
                    vec![
                        ("owner", value(owner.clone())),
                        ("scope", value(scope)),
                        ("changes", value(changes.clone())),
                        ("evidence", value(evidence.clone())),
                    ],
                )
                .await
            {
                Ok(()) => return Ok(()),
                Err(error) if is_transaction_conflict(&error) && attempt < 2 => {
                    tokio::time::sleep(std::time::Duration::from_millis(20_u64 << attempt)).await;
                    attempt += 1;
                }
                Err(error) if is_transaction_conflict(&error) => {
                    return Err(SurrealError::Transaction(
                        "retry budget exhausted for semantic memory reconciliation".into(),
                    )
                    .into());
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    async fn list_semantic_conflicts(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SemanticConflictRow>> {
        let rows: Vec<SemanticConflictEvidence> = self.engine.query_with(
            "SELECT * FROM semantic_memory_conflict WHERE owner_id = $owner AND scope = $scope ORDER BY created_at DESC LIMIT $limit;",
            vec![("owner", value(self.repository_owner()?)), ("scope", value(scope)), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await?;
        Ok(rows
            .into_iter()
            .map(|row| crate::SemanticConflictRow {
                id: row.evidence_id,
                scope: row.scope,
                subject: row.subject,
                predicate: row.predicate,
                record_a: row.record_a,
                record_b: row.record_b,
                detail: row.detail,
                outcome: row.outcome,
                created_at: row.created_at.to_string(),
            })
            .collect())
    }

    async fn delete_semantic(&self, id: &str) -> phoenix_core::Result<bool> {
        let rows: Vec<SemanticRecord> = self
            .engine
            .query_with(
                "DELETE memory_semantic WHERE id = $id AND owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", value(RecordId::new("memory_semantic", id))),
                    ("owner", value(self.repository_owner()?)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    async fn insert_procedural(&self, row: &crate::ProceduralRow) -> phoenix_core::Result<()> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct ExistingProcedure {
            record_id: String,
        }
        let owner = self.repository_owner()?;
        let existing: Vec<ExistingProcedure> = self.engine.query_with(
            "SELECT record_id FROM memory_procedural WHERE owner_id = $owner AND scope = $scope AND skill_id = $skill LIMIT 1;",
            vec![("owner", value(owner)), ("scope", value(row.scope.as_str())), ("skill", value(row.skill_id.as_str()))],
        ).await?;
        if let Some(record) = existing.first() {
            let rows: Vec<ProceduralRecord> = self.engine.query_with(
                "UPDATE memory_procedural SET title = $title, steps = $steps, updated_at = time::now() WHERE id = $id AND owner_id = $owner RETURN AFTER;",
                vec![("title", value(row.title.as_str())), ("steps", value(row.steps.as_str())), ("id", value(RecordId::new("memory_procedural", record.record_id.as_str()))), ("owner", value(owner))],
            ).await?;
            if rows.is_empty() {
                return Err(phoenix_core::PhoenixError::Storage(
                    "procedure disappeared during update".into(),
                ));
            }
            return Ok(());
        }
        let record = ProceduralRecord {
            record_id: row.id.clone(),
            owner_id: owner.to_string(),
            scope: row.scope.clone(),
            skill_id: row.skill_id.clone(),
            title: row.title.clone(),
            steps: row.steps.clone(),
            success_count: row.success_count,
            failure_count: row.failure_count,
            created_at: parse_datetime(&row.created_at)?,
            updated_at: row.updated_at.as_deref().map(parse_datetime).transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<ProceduralRecord>>(RecordId::new("memory_procedural", row.id.as_str()))
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store procedural memory: {error}"))
            })?;
        Ok(())
    }

    async fn delete_procedural(&self, id: &str) -> phoenix_core::Result<bool> {
        let rows: Vec<ProceduralRecord> = self
            .engine
            .query_with(
                "DELETE memory_procedural WHERE id = $id AND owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", value(RecordId::new("memory_procedural", id))),
                    ("owner", value(self.repository_owner()?)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value_text: &str,
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        let owner = self.repository_owner()?;
        let existing: Vec<WorkingRecord> = self.engine.query_with(
            "SELECT * FROM memory_working WHERE owner_id = $owner AND scope = $scope AND task_id = $task AND key = $key LIMIT 1;",
            vec![("owner", value(owner)), ("scope", value(scope)), ("task", value(task_id)), ("key", value(key))],
        ).await?;
        if let Some(record) = existing.first() {
            self.engine.query_with::<WorkingRecord>(
                "UPDATE memory_working SET value = $value, expires_at = $expires WHERE id = $id AND owner_id = $owner;",
                vec![("value", value(value_text)), ("expires", optional(expires_at.map(parse_datetime).transpose()?)),
                    ("id", value(RecordId::new("memory_working", record.record_id.as_str()))), ("owner", value(owner))],
            ).await?;
        } else {
            let record = WorkingRecord {
                id: RecordId::new("memory_working", id),
                record_id: id.to_string(),
                owner_id: owner.to_string(),
                scope: scope.to_string(),
                task_id: task_id.to_string(),
                key: key.to_string(),
                value: value_text.to_string(),
                created_at: now(),
                expires_at: expires_at.map(parse_datetime).transpose()?,
            };
            self.engine
                .db()
                .upsert::<Option<WorkingRecord>>(record.id.clone())
                .content(record)
                .await
                .map_err(|error| {
                    SurrealError::Record(format!("cannot store working memory: {error}"))
                })?;
        }
        Ok(())
    }

    async fn list_working(&self, scope: &str) -> phoenix_core::Result<Vec<crate::WorkingRow>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT * FROM memory_working WHERE owner_id = $owner AND scope = $scope",
                    "record_id",
                    &[
                        ("owner", value(self.repository_owner()?)),
                        ("scope", value(scope)),
                    ],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &WorkingRecord| row.record_id.as_str(),
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows.into_iter().map(working_row).collect())
    }

    async fn clear_working(&self, scope: &str) -> phoenix_core::Result<usize> {
        let rows: Vec<WorkingRecord> = self
            .engine
            .query_with(
                "DELETE memory_working WHERE owner_id = $owner AND scope = $scope RETURN BEFORE;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                ],
            )
            .await?;
        Ok(rows.len())
    }

    async fn delete_working(&self, scope: &str, id: &str) -> phoenix_core::Result<bool> {
        let rows: Vec<WorkingRecord> = self
            .engine
            .query_with(
                "DELETE memory_working WHERE owner_id = $owner AND scope = $scope AND id = $id RETURN BEFORE;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("id", value(RecordId::new("memory_working", id))),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    async fn insert_prospective(&self, row: &crate::ProspectiveRow) -> phoenix_core::Result<()> {
        let record = ProspectiveRecord {
            id: RecordId::new("memory_prospective", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.repository_owner()?.to_string(),
            scope: row.scope.clone(),
            intent: row.intent.clone(),
            state: row.state.clone(),
            trigger: row.trigger.clone(),
            due_at: row.due_at.as_deref().map(parse_datetime).transpose()?,
            created_at: parse_datetime(&row.created_at)?,
            completed_at: row
                .completed_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?,
        };
        self.engine
            .db()
            .upsert::<Option<ProspectiveRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store prospective memory: {error}"))
            })?;
        Ok(())
    }

    async fn list_prospective(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::ProspectiveRow>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT * FROM memory_prospective WHERE owner_id = $owner AND scope = $scope",
                    "record_id",
                    &[
                        ("owner", value(self.repository_owner()?)),
                        ("scope", value(scope)),
                    ],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &ProspectiveRecord| row.record_id.as_str(),
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows.into_iter().map(prospective_row).collect())
    }

    async fn resolve_prospective(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        let rows: Vec<ProspectiveRecord> = self.engine.query_with(
            "UPDATE memory_prospective SET state = $state, completed_at = time::now() WHERE id = $id AND owner_id = $owner AND state = 'pending' RETURN AFTER;",
            vec![("state", value(state)), ("id", value(RecordId::new("memory_prospective", id))), ("owner", value(self.repository_owner()?))],
        ).await?;
        Ok(!rows.is_empty())
    }

    async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> phoenix_core::Result<()> {
        let id = format!("mcon_{}", phoenix_core::MemoryId::new().simple());
        self.engine
            .execute_with(
                "CREATE memory_consolidation_event SET record_id = $id, owner_id = $owner, scope = $scope, from_tier = $from, to_tier = $to, moved = $moved, detail = $detail, created_at = time::now() RETURN NONE;",
                vec![
                    ("id", value(id.as_str())),
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("from", value(from_tier)),
                    ("to", value(to_tier)),
                    ("moved", value(moved as i64)),
                    (
                        "detail",
                        value(serde_json::json!({"identifiers": identifiers})),
                    ),
                ],
            )
            .await?;
        Ok(())
    }

    async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::VectorCandidate>> {
        let owner = self.repository_owner()?;
        let ids: Vec<VectorRecordId> = self.engine.query_with(
            "SELECT record_id FROM memory_vector WHERE owner_id = $owner AND ($scope = NONE OR scope = $scope) AND record_id IN (SELECT VALUE record_id FROM memory_item WHERE owner_id = $owner AND ($scope = NONE OR scope = $scope) AND ($kinds = [] OR memory_type IN $kinds) AND state = 'active') ORDER BY updated_at DESC LIMIT $limit;",
            vec![("owner", value(owner)), ("scope", optional(scope)),
                ("kinds", value(kinds.to_vec())), ("limit", value(limit.clamp(1, 1_000) as i64))],
        ).await?;
        let mut candidates = Vec::with_capacity(ids.len());
        for vector in ids {
            if let Some(row) = self.get_phoenix_row(owner, &vector.record_id).await? {
                let Some(bytes) = row.embedding.as_deref() else {
                    continue;
                };
                let Some(dim) = row.embedding_dim else {
                    continue;
                };
                let Some(embedding) = crate::memory_records::decode_embedding(bytes, dim) else {
                    continue;
                };
                let embedding_model = row.embedding_model.clone();
                candidates.push(crate::VectorCandidate {
                    row,
                    embedding,
                    embedding_dim: dim,
                    embedding_model,
                });
            }
        }
        Ok(candidates)
    }

    async fn expire_memory_records(&self) -> phoenix_core::Result<usize> {
        let rows: Vec<MemoryRecord> = self.engine.query_with(
            "UPDATE memory_item SET state = 'expired', updated_at = time::now() WHERE owner_id = $owner AND expires_at != NONE AND expires_at <= time::now() AND state = 'active' RETURN AFTER;",
            vec![("owner", value(self.repository_owner()?))],
        ).await?;
        Ok(rows.len())
    }

    async fn prune_expired_memories(&self) -> phoenix_core::Result<usize> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct ExpiredId {
            record_id: String,
        }
        let owner = self.repository_owner()?;
        let mut removed = 0usize;
        loop {
            let ids: Vec<ExpiredId> = self.engine.query_with(
                "SELECT record_id FROM memory_item WHERE owner_id = $owner AND expires_at != NONE AND expires_at <= time::now() ORDER BY expires_at LIMIT 500;",
                vec![("owner", value(owner))],
            ).await?;
            if ids.is_empty() {
                break;
            }
            let mut batch_removed = 0usize;
            for id in ids {
                if self.forget(owner, &id.record_id).await? {
                    batch_removed += 1;
                }
            }
            removed += batch_removed;
            if batch_removed == 0 {
                break;
            }
        }
        Ok(removed)
    }

    async fn prune_duplicate_memories(&self) -> phoenix_core::Result<usize> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct HashedMemory {
            record_id: String,
            content_hash: Option<String>,
            scope: String,
            memory_type: String,
        }

        let owner = self.repository_owner()?;
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT record_id, content_hash, scope, memory_type FROM memory_item \
                     WHERE owner_id = $owner AND content_hash != NONE",
                    "record_id",
                    &[("owner", value(owner))],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &HashedMemory| row.record_id.as_str(),
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut groups = std::collections::BTreeMap::<(String, String, String), Vec<String>>::new();
        for row in rows {
            if let Some(hash) = row.content_hash {
                groups
                    .entry((row.scope, row.memory_type, hash))
                    .or_default()
                    .push(row.record_id);
            }
        }

        let mut duplicates = Vec::new();
        for mut ids in groups.into_values().filter(|ids| ids.len() > 1) {
            ids.sort();
            ids.pop();
            duplicates.extend(ids);
        }

        let mut removed = 0;
        for id in duplicates {
            if self.forget(owner, &id).await? {
                removed += 1;
            }
        }
        Ok(removed)
    }

    async fn clear_owner_memory(&self) -> phoenix_core::Result<Vec<(String, usize)>> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct TierCount {
            total: i64,
        }

        let owner = self.repository_owner()?;
        let mut cleared = Vec::new();
        // Every tier table carries owner_id, so deleting by owner (instead of
        // the single `workspace` scope) is what a full clear means. The
        // repository is owner-scoped by the caller, so this never crosses
        // tenants. The table names are fixed literals below, never input.
        for (tier, table) in [
            ("episodic", "memory_episodic"),
            ("semantic", "memory_semantic"),
            ("procedural", "memory_procedural"),
            ("working", "memory_working"),
            ("prospective", "memory_prospective"),
            ("items", "memory_item"),
            ("vectors", "memory_vector"),
            ("relations", "memory_rel"),
        ] {
            // `RETURN BEFORE` would ship every deleted record (including
            // embeddings) back just to count it, so count first and delete.
            // A concurrent writer can shift the reported number; it cannot
            // narrow what is deleted, which stays owner-wide.
            let counts: Vec<TierCount> = self
                .engine
                .query_with(
                    &format!(
                        "SELECT count() AS total FROM {table} WHERE owner_id = $owner GROUP ALL;"
                    ),
                    vec![("owner", value(owner))],
                )
                .await?;
            self.engine
                .execute_with(
                    &format!("DELETE {table} WHERE owner_id = $owner;"),
                    vec![("owner", value(owner))],
                )
                .await?;
            let removed = counts
                .first()
                .map_or(0, |row| usize::try_from(row.total.max(0)).unwrap_or(0));
            cleared.push((tier.to_string(), removed));
        }
        Ok(cleared)
    }

    async fn failure_counts(&self) -> phoenix_core::Result<Vec<(String, usize)>> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct FailureCount {
            failure_class: Option<String>,
            total: i64,
        }

        let rows: Vec<FailureCount> = self
            .engine
            .query_with(
                "SELECT failure_class, count() AS total FROM run \
                 WHERE owner_id = $owner AND state = 'failed' GROUP BY failure_class \
                 ORDER BY total DESC;",
                vec![("owner", value(self.repository_owner()?))],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                (
                    row.failure_class
                        .unwrap_or_else(|| "unclassified".to_string()),
                    row.total.max(0) as usize,
                )
            })
            .collect())
    }

    async fn memory_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::MemoryHealthCounters> {
        let owner = self.repository_owner()?;
        let states: Vec<MemoryStateCount> = self.engine.query_with(
            "SELECT state, count() AS total FROM memory_item WHERE owner_id = $owner AND scope = $scope GROUP BY state;",
            vec![("owner", value(owner)), ("scope", value(scope))],
        ).await?;
        let vector_live: Vec<MemoryScalarCount> = self.engine.query_with(
            "SELECT count() AS total FROM memory_vector WHERE owner_id = $owner AND scope = $scope AND record_id IN (SELECT VALUE record_id FROM memory_item WHERE owner_id = $owner AND scope = $scope AND state = 'active') GROUP ALL;",
            vec![("owner", value(owner)), ("scope", value(scope))],
        ).await?;
        let vector_total: Vec<MemoryScalarCount> = self.engine.query_with(
            "SELECT count() AS total FROM memory_vector WHERE owner_id = $owner AND scope = $scope GROUP ALL;",
            vec![("owner", value(owner)), ("scope", value(scope))],
        ).await?;
        let conflicts: Vec<MemoryScalarCount> = self.engine.query_with(
            "SELECT count() AS total FROM memory_conflict WHERE owner_id = $owner AND scope = $scope AND status = 'open' GROUP ALL;",
            vec![("owner", value(owner)), ("scope", value(scope))],
        ).await?;
        // MEMM-6: these used to be hardcoded zeros, so the sentinel repair path
        // could never fire. A live row whose full-text document is empty or out
        // of date cannot be found by keyword search, and a vector index row with
        // no record behind it is an orphaned entry, so both are counted from
        // the rows instead of assumed healthy.
        let missing: Vec<MemoryScalarCount> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
                   AND (string::trim(search_text) = '' OR search_text != \
                        string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' '))) \
                 GROUP ALL;",
                vec![("owner", value(owner)), ("scope", value(scope))],
            )
            .await?;
        let orphaned: Vec<MemoryScalarCount> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM memory_vector \
                 WHERE owner_id = $owner AND scope = $scope \
                   AND record_id NOT IN (SELECT VALUE record_id FROM memory_item \
                                         WHERE owner_id = $owner AND scope = $scope) \
                 GROUP ALL;",
                vec![("owner", value(owner)), ("scope", value(scope))],
            )
            .await?;
        let count = |state: &str| {
            states
                .iter()
                .find(|row| row.state == state)
                .map_or(0, |row| row.total.max(0) as usize)
        };
        let embedded = vector_live
            .first()
            .map_or(0, |row| row.total.max(0) as usize);
        Ok(crate::MemoryHealthCounters {
            live: count("active"),
            expired: count("expired"),
            superseded: count("superseded"),
            refuted: count("refuted"),
            embedded,
            vectors: vector_total
                .first()
                .map_or(0, |row| row.total.max(0) as usize),
            missing_from_index: missing.first().map_or(0, |row| row.total.max(0) as usize),
            orphaned_index: orphaned.first().map_or(0, |row| row.total.max(0) as usize),
            open_conflicts: conflicts.first().map_or(0, |row| row.total.max(0) as usize),
        })
    }

    /// Exact per-tier counts (MEMM-4). The default implementation counts one
    /// capped page per tier, so a tier larger than the page reports a short
    /// total; a COUNT over each tier table is exact.
    async fn cognitive_overview(&self, scope: &str) -> phoenix_core::Result<Vec<(String, usize)>> {
        let owner = self.repository_owner()?;
        let mut tiers = Vec::with_capacity(5);
        for (tier, table) in [
            ("episodic", "memory_episodic"),
            ("semantic", "memory_semantic"),
            ("procedural", "memory_procedural"),
            ("working", "memory_working"),
            ("prospective", "memory_prospective"),
        ] {
            tiers.push((
                tier.to_string(),
                count_scope_rows(&self.engine, table, owner, scope).await?,
            ));
        }
        Ok(tiers)
    }

    async fn memory_age_profile(&self, scope: &str) -> phoenix_core::Result<Vec<crate::MemoryAge>> {
        let mut records = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT record_id, memory_type, source_kind, created_at FROM memory_item \
                     WHERE owner_id = $owner AND scope = $scope AND state = 'active'",
                    "record_id",
                    &[
                        ("owner", value(self.repository_owner()?)),
                        ("scope", value(scope)),
                    ],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &MemoryProfileRecord| row.record_id.as_str(),
                )
                .await?;
            records.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let now = chrono::Utc::now();
        let mut groups = std::collections::BTreeMap::<String, (usize, f64)>::new();
        for record in records {
            let age = (now - record.created_at.into_inner()).num_seconds().max(0) as f64 / 86_400.0;
            let entry = groups.entry(record.memory_type).or_default();
            entry.0 += 1;
            entry.1 += age;
        }
        Ok(groups
            .into_iter()
            .map(|(kind, (count, total_days))| crate::MemoryAge {
                kind,
                count,
                average_age_days: total_days / count as f64,
            })
            .collect())
    }

    async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryCapture>> {
        let mut records = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT record_id, memory_type, source_kind, created_at FROM memory_item \
                     WHERE owner_id = $owner AND scope = $scope AND source_kind != NONE",
                    "record_id",
                    &[
                        ("owner", value(self.repository_owner()?)),
                        ("scope", value(scope)),
                    ],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &MemoryProfileRecord| row.record_id.as_str(),
                )
                .await?;
            records.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut groups =
            std::collections::BTreeMap::<(String, String), (usize, Option<Datetime>)>::new();
        for record in records {
            let Some(source_kind) = record.source_kind else {
                continue;
            };
            let key = (source_kind, record.memory_type);
            let entry = groups.entry(key).or_insert((0, None));
            entry.0 += 1;
            if entry
                .1
                .as_ref()
                .is_none_or(|current| current < &record.created_at)
            {
                entry.1 = Some(record.created_at);
            }
        }
        let mut captures: Vec<_> = groups
            .into_iter()
            .map(
                |((source_kind, kind), (count, last_captured_at))| crate::MemoryCapture {
                    source_kind,
                    kind,
                    count,
                    last_captured_at: last_captured_at.map(|time| time.to_string()),
                },
            )
            .collect();
        captures.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.source_kind.cmp(&b.source_kind))
                .then_with(|| a.kind.cmp(&b.kind))
        });
        captures.truncate(limit.clamp(1, 500));
        Ok(captures)
    }

    async fn insert_pending_memory_proposal(
        &self,
        row: &crate::PendingMemoryProposalRow,
    ) -> phoenix_core::Result<()> {
        let proposal: crate::records::PendingMemoryProposal =
            serde_json::from_str(&row.proposal_json).map_err(|error| {
                phoenix_core::PhoenixError::Invalid(format!(
                    "invalid pending memory proposal: {error}"
                ))
            })?;
        if proposal.id != row.id || proposal.reason != row.reason {
            return Err(phoenix_core::PhoenixError::Invalid(
                "pending proposal row and payload do not agree".into(),
            ));
        }
        let record = PendingProposalRecord {
            id: RecordId::new("memory_proposal", row.id.clone()),
            proposal_id: row.id.clone(),
            owner_id: self.repository_owner()?.to_string(),
            scope: proposal.scope,
            kind: proposal.kind,
            content: proposal.content,
            summary: proposal.summary,
            tags: proposal.tags,
            confidence: proposal.confidence.clamp(0.0, 1.0),
            salience: proposal.salience.clamp(0.0, 1.0),
            reason: row.reason.clone(),
            source_ids: Vec::new(),
            created_at: parse_datetime(&row.created_at)?,
            proposal_json: Some(row.proposal_json.clone()),
        };
        self.engine
            .db()
            .upsert::<Option<PendingProposalRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot store pending memory proposal: {error}"))
            })?;
        Ok(())
    }

    async fn list_pending_memory_proposals(
        &self,
    ) -> phoenix_core::Result<Vec<crate::PendingMemoryProposalRow>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .memory_page(
                    "SELECT * FROM memory_proposal WHERE owner_id = $owner AND proposal_json != NONE",
                    "proposal_id",
                    &[("owner", value(self.repository_owner()?))],
                    cursor.as_deref(),
                    Self::LIST_PAGE_SIZE,
                    |row: &PendingProposalRecord| row.proposal_id.as_str(),
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.proposal_id.cmp(&b.proposal_id))
        });
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                Some(crate::PendingMemoryProposalRow {
                    id: row.proposal_id,
                    proposal_json: row.proposal_json?,
                    reason: row.reason,
                    created_at: row.created_at.to_string(),
                })
            })
            .collect())
    }

    async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::PendingMemoryProposalRow>> {
        let rows: Vec<PendingProposalRecord> = self.engine.query_with(
            "SELECT * FROM memory_proposal WHERE proposal_id = $id AND owner_id = $owner AND proposal_json != NONE LIMIT 1;",
            vec![("id", value(id)), ("owner", value(self.repository_owner()?))],
        ).await?;
        Ok(rows.into_iter().next().and_then(|row| {
            Some(crate::PendingMemoryProposalRow {
                id: row.proposal_id,
                proposal_json: row.proposal_json?,
                reason: row.reason,
                created_at: row.created_at.to_string(),
            })
        }))
    }

    async fn reject_pending_memory_proposal(&self, id: &str) -> phoenix_core::Result<bool> {
        let rows: Vec<PendingProposalRecord> = self.engine.query_with(
            "DELETE memory_proposal WHERE proposal_id = $id AND owner_id = $owner AND proposal_json != NONE RETURN BEFORE;",
            vec![("id", value(id)), ("owner", value(self.repository_owner()?))],
        ).await?;
        Ok(!rows.is_empty())
    }

    async fn delete_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        Ok(self.forget(self.repository_owner()?, id).await?)
    }

    async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::LexicalHit>> {
        let owner = self.repository_owner()?;
        let (rows, _) = match scope {
            Some(scope) => {
                self.recall_phoenix_rows(owner, scope, match_expression, None, limit)
                    .await?
            }
            None => {
                self.recall_phoenix_rows_all_scopes(owner, match_expression, None, limit)
                    .await?
            }
        };
        Ok(rows
            .into_iter()
            .filter_map(|(row, hit)| {
                hit.bm25.map(|score| crate::LexicalHit {
                    record_id: row.id,
                    score,
                })
            })
            .collect())
    }

    async fn update_memory_fts(&self, record_id: &str, _body: &str) -> phoenix_core::Result<()> {
        // `search_text` is a schema-computed field (`VALUE string::concat(...)`),
        // so the database derives the document from the row on every write and
        // a caller-supplied body cannot be stored. Rewriting the row is the
        // supported update; a missing record is an error, not a silent no-op.
        if self.rewrite_fts_document(record_id).await?.is_some() {
            return Ok(());
        }
        Err(phoenix_core::PhoenixError::Storage(format!(
            "memory record {record_id} does not exist for a full-text update"
        )))
    }

    async fn delete_memory_fts(&self, record_id: &str) -> phoenix_core::Result<bool> {
        // The full-text index is maintained by SurrealDB from `memory_item`,
        // so there is no separate entry to delete: forgetting the record
        // removes it from the index in the same transaction. Report that
        // honestly instead of pretending an entry was removed.
        let _ = record_id;
        Ok(false)
    }

    async fn rebuild_memory_fts(&self) -> phoenix_core::Result<usize> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct DocumentRow {
            search_text: Option<String>,
        }
        #[derive(Debug, Deserialize, SurrealValue)]
        struct OrphanRow {
            record_id: String,
        }
        let owner = self.repository_owner()?;
        // Rewrite every document from its row; SurrealDB recomputes the
        // schema-owned value and reindexes it in the same write.
        let rebuilt: Vec<DocumentRow> = self
            .engine
            .query_with(
                "UPDATE memory_item SET search_text = \
                 string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' ')) \
                 WHERE owner_id = $owner RETURN AFTER;",
                vec![("owner", value(owner))],
            )
            .await?;
        // Index rows whose record is gone are unreachable; drop them so the
        // orphan counter can actually clear.
        let orphans: Vec<OrphanRow> = self
            .engine
            .query_with(
                "SELECT record_id FROM memory_vector WHERE owner_id = $owner AND \
                 record_id NOT IN (SELECT VALUE record_id FROM memory_item WHERE owner_id = $owner);",
                vec![("owner", value(owner))],
            )
            .await?;
        if !orphans.is_empty() {
            self.engine
                .execute_with(
                    "DELETE memory_vector WHERE owner_id = $owner AND \
                     record_id NOT IN (SELECT VALUE record_id FROM memory_item WHERE owner_id = $owner);",
                    vec![("owner", value(owner))],
                )
                .await?;
        }
        Ok(rebuilt.len() + orphans.len())
    }

    async fn reindex_memory_record(&self, record_id: &str) -> phoenix_core::Result<bool> {
        // Report a record as reindexed only when its document is really
        // findable afterwards: a record with nothing to index keeps an empty
        // document and is not a successful reindex.
        Ok(self
            .rewrite_fts_document(record_id)
            .await?
            .is_some_and(|document| !document.trim().is_empty()))
    }

    async fn get_memory_record_by_key(
        &self,
        scope: &str,
        key: &str,
    ) -> phoenix_core::Result<Option<crate::MemoryRow>> {
        #[derive(Debug, Deserialize, SurrealValue)]
        struct KeyRecord {
            record_id: String,
        }
        let rows: Vec<KeyRecord> = self
            .engine
            .query_with(
                "SELECT record_id FROM memory_item WHERE owner_id = $owner AND scope = $scope \
             AND key = $key AND state = 'active' LIMIT 1;",
                vec![
                    ("owner", value(self.repository_owner()?)),
                    ("scope", value(scope)),
                    ("key", value(key)),
                ],
            )
            .await?;
        let Some(id) = rows.first().map(|row| row.record_id.as_str()) else {
            return Ok(None);
        };
        Ok(self.get_phoenix_row(self.repository_owner()?, id).await?)
    }

    async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        let owner = self.repository_owner()?;
        let (rows, _) = match scope {
            Some(scope) => {
                self.recall_phoenix_rows(owner, scope, query, None, limit)
                    .await?
            }
            None => {
                self.recall_phoenix_rows_all_scopes(owner, query, None, limit)
                    .await?
            }
        };
        Ok(rows.into_iter().map(|(row, _)| row).collect())
    }

    async fn get_memory(&self, id: &str) -> phoenix_core::Result<Option<crate::MemoryRow>> {
        Ok(self.get_phoenix_row(self.repository_owner()?, id).await?)
    }

    async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.search_memory(&terms.join(" "), scope, limit).await
    }

    async fn native_memory_recall(
        &self,
        query: &str,
        scope: Option<&str>,
        embedding: Option<&[f32]>,
        candidate_limit: usize,
    ) -> phoenix_core::Result<Option<Vec<crate::NativeMemoryHit>>> {
        if embedding.is_some_and(|vector| vector.len() != crate::schema::EMBEDDING_DIMENSION) {
            return Ok(None);
        }
        let owner = self.repository_owner()?;
        let (rows, _) = match scope {
            Some(scope) => {
                self.recall_phoenix_rows(
                    owner,
                    scope,
                    query,
                    embedding.map(<[f32]>::to_vec),
                    candidate_limit,
                )
                .await?
            }
            None => {
                self.recall_phoenix_rows_all_scopes(
                    owner,
                    query,
                    embedding.map(<[f32]>::to_vec),
                    candidate_limit,
                )
                .await?
            }
        };
        Ok(Some(
            rows.into_iter()
                .map(|(row, hit)| crate::NativeMemoryHit {
                    row,
                    fusion: hit.rrf_score,
                    lexical_rank: hit.lexical_rank,
                    vector_rank: hit.vector_rank,
                })
                .collect(),
        ))
    }

    fn has_native_memory_recall(&self) -> bool {
        true
    }

    async fn journal_recall(
        &self,
        _scope: &str,
        _query: &str,
        _tiers: &[String],
        _hits: &[String],
    ) -> phoenix_core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod recall_adapter_tests {
    use super::*;

    #[test]
    fn canonical_query_adapter_keeps_owner_scope_pool_and_all_scopes() {
        let mut canonical =
            crate::memory_substrate::RecallQuery::new("owner-a", "deploy", vec![0.1; 128]);
        canonical.limit = 9;
        canonical.scope = Some("team".into());

        let repository = RecallQuery::from(&canonical);
        assert_eq!(repository.owner_id, "owner-a");
        assert_eq!(repository.scope, "team");
        assert!(!repository.all_scopes);
        assert_eq!(
            repository.candidate_pool, 64,
            "9 * 4 saturates at the 64 floor"
        );
        assert_eq!(repository.vector.as_ref().map(Vec::len), Some(128));

        let restored = crate::memory_substrate::RecallQuery::from(&repository);
        assert_eq!(restored.owner, "owner-a");
        assert_eq!(restored.scope.as_deref(), Some("team"));
        assert_eq!(restored.limit, 9);

        let all = RecallQuery::lexical("deploy", "owner-a", "*", 40);
        assert!(all.all_scopes);
        assert_eq!(all.candidate_pool, 160);
        let canonical_all = crate::memory_substrate::RecallQuery::from(&all);
        assert_eq!(canonical_all.scope, None);
        assert!(canonical_all.query_vector.is_empty());
    }

    #[test]
    fn canonical_limit_remains_twenty_while_plugin_strategy_defaults_to_ten() {
        let canonical = crate::memory_substrate::RecallQuery::default();
        assert_eq!(canonical.limit, 20);
        let repository = RecallQuery::from(&canonical);
        assert_eq!(repository.limit, 20);
        assert_eq!(
            crate::memory_substrate::RecallQuery::from(&repository).limit,
            20
        );
    }
}

#[cfg(test)]
mod health_counter_tests {
    use super::*;
    use crate::MemoryRepository;

    const OWNER: &str = "health-owner";
    const SCOPE: &str = "health-scope";

    async fn scoped_repository() -> (SurrealEngine, std::sync::Arc<dyn MemoryRepository>) {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("open the isolated engine");
        let repository = SurrealMemoryStore::new(engine.clone()).scoped_to(OWNER);
        (engine, repository)
    }

    /// MEMM-6: `memory_health` hardcoded `missing_from_index` and
    /// `orphaned_index` to zero, so the repair path in the sentinel could never
    /// fire. Seed one live record whose full-text document is empty (the FTS
    /// index has nothing to find it by) and one vector index row with no
    /// record behind it, then require both counters to report them.
    #[tokio::test]
    async fn health_reports_missing_fts_documents_and_orphaned_index_rows() {
        let (engine, repository) = scoped_repository().await;
        engine
            .execute_with(
                "CREATE memory_item CONTENT { \
                   record_id: 'health-empty-doc', owner_id: $owner, scope: $scope, \
                   memory_type: 'note', content: '', \
                   created_at: time::now(), updated_at: time::now() };",
                vec![("owner", value(OWNER)), ("scope", value(SCOPE))],
            )
            .await
            .expect("seed a record with an empty FTS document");
        engine
            .execute_with(
                "CREATE memory_vector CONTENT { \
                   record_id: 'health-orphan-vector', owner_id: $owner, scope: $scope, \
                   embedding: $embedding, embedding_dim: $dimension, \
                   updated_at: time::now() };",
                vec![
                    ("owner", value(OWNER)),
                    ("scope", value(SCOPE)),
                    (
                        "embedding",
                        value(vec![0.1f64; crate::schema::EMBEDDING_DIMENSION]),
                    ),
                    (
                        "dimension",
                        value(crate::schema::EMBEDDING_DIMENSION as i64),
                    ),
                ],
            )
            .await
            .expect("seed an orphaned vector index row");

        let health = repository
            .memory_health(SCOPE)
            .await
            .expect("read memory health");

        assert_eq!(
            health.missing_from_index, 1,
            "a live record with an empty FTS document must be reported missing"
        );
        assert_eq!(
            health.orphaned_index, 1,
            "a vector index row without a record must be reported orphaned"
        );
    }
}

#[cfg(test)]
mod tier_total_tests {
    use super::*;
    use crate::MemoryRepository;

    /// MEMM-4: the export totals came from capped reads (500 episodic, 100
    /// local), so a larger tier was silently truncated. Seed more than the old
    /// caps and require the tier read and the overview total to be exact.
    #[tokio::test]
    async fn tier_totals_are_exact_past_the_old_read_caps() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("open the isolated engine");
        let repository = SurrealMemoryStore::new(engine.clone()).scoped_to("tier-owner");
        engine
            .execute_with(
                "FOR $i IN 0..1001 { \
                   CREATE memory_episodic CONTENT { \
                     record_id: string::concat('ep-', <string>$i), \
                     owner_id: 'tier-owner', scope: 'tier-scope', \
                     content: 'episode', created_at: time::now() }; };",
                vec![],
            )
            .await
            .expect("seed episodes past the old caps");

        let episodes = repository
            .list_episodic("tier-scope", 2_000)
            .await
            .expect("list episodes");
        assert!(
            episodes.len() > 1_000,
            "the seed must exceed the old 500/1000 read caps, got {}",
            episodes.len()
        );
        let overview = repository
            .cognitive_overview("tier-scope")
            .await
            .expect("tier overview");
        let episodic = overview
            .iter()
            .find(|(tier, _)| tier == "episodic")
            .map(|(_, count)| *count);
        assert_eq!(
            episodic,
            Some(episodes.len()),
            "the tier total is a COUNT, not a capped page"
        );
    }
}

#[cfg(test)]
mod repair_tests {
    use super::*;
    use crate::MemoryRepository;

    const OWNER: &str = "repair-owner";
    const SCOPE: &str = "repair-scope";

    async fn scoped_repository() -> (SurrealEngine, std::sync::Arc<dyn MemoryRepository>) {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("open the isolated engine");
        let repository = SurrealMemoryStore::new(engine.clone()).scoped_to(OWNER);
        (engine, repository)
    }

    /// Leaves one record with an empty document while its content is present:
    /// a legacy row written before the current `search_text` definition (the
    /// 0111 backfill only rewrote documents that contained `NONE`). The field
    /// is temporarily redefined without its VALUE clause to seed that state,
    /// then the real definition is restored.
    async fn seed_stale_document(engine: &SurrealEngine) {
        engine
            .execute_with(
                "DEFINE FIELD OVERWRITE search_text ON memory_item TYPE string;",
                vec![],
            )
            .await
            .expect("suspend the computed document");
        engine
            .execute_with(
                "CREATE memory_item:legacy CONTENT { \
                   record_id: 'legacy', owner_id: $owner, scope: $scope, \
                   memory_type: 'note', content: 'findable legacy words', \
                   confidence: 0.0, salience: 0.0, importance: 0.0, uncertainty: 0.0, \
                   search_text: '', created_at: time::now(), updated_at: time::now() };",
                vec![("owner", value(OWNER)), ("scope", value(SCOPE))],
            )
            .await
            .expect("seed a legacy record with an empty document");
        engine
            .execute_with(
                "DEFINE FIELD OVERWRITE search_text ON memory_item TYPE string \
                 VALUE string::concat(content, ' ', summary ?? '', ' ', array::join(tags, ' '));",
                vec![],
            )
            .await
            .expect("restore the computed document");
    }

    /// MEMM-6: the repair answered `true` for any record that existed, so a
    /// record with nothing to index was counted as repaired and a legacy empty
    /// document was never rewritten. Reindex must write the document and
    /// report a record with nothing to index as not rebuilt.
    #[tokio::test]
    async fn reindex_rewrites_a_stale_document_and_refuses_an_unindexable_one() {
        let (engine, repository) = scoped_repository().await;
        seed_stale_document(&engine).await;
        engine
            .execute_with(
                "CREATE memory_item:unindexable CONTENT { \
                   record_id: 'unindexable', owner_id: $owner, scope: $scope, \
                   memory_type: 'note', content: '', \
                   confidence: 0.0, salience: 0.0, importance: 0.0, uncertainty: 0.0, \
                   created_at: time::now(), updated_at: time::now() };",
                vec![("owner", value(OWNER)), ("scope", value(SCOPE))],
            )
            .await
            .expect("seed a record with nothing to index");

        assert!(
            repository
                .reindex_memory_record("legacy")
                .await
                .expect("reindex the legacy record"),
            "a record whose content is present must be reported reindexed"
        );
        assert!(
            !repository
                .reindex_memory_record("unindexable")
                .await
                .expect("reindex the unindexable record"),
            "a record with an empty document must not be reported reindexed"
        );
        let health = repository
            .memory_health(SCOPE)
            .await
            .expect("read memory health");
        assert_eq!(
            health.missing_from_index, 1,
            "only the record with nothing to index may stay missing"
        );
    }

    /// MEMM-6: the rebuild was `Ok(0)`, so the sentinel could claim orphaned
    /// entries were removed while nothing happened. The rebuild must rewrite
    /// the documents and drop index rows whose record is gone.
    #[tokio::test]
    async fn rebuild_rewrites_documents_and_drops_orphaned_index_rows() {
        let (engine, repository) = scoped_repository().await;
        seed_stale_document(&engine).await;
        engine
            .execute_with(
                "CREATE memory_vector CONTENT { \
                   record_id: 'orphan-vector', owner_id: $owner, scope: $scope, \
                   embedding: $embedding, embedding_dim: $dimension, \
                   updated_at: time::now() };",
                vec![
                    ("owner", value(OWNER)),
                    ("scope", value(SCOPE)),
                    (
                        "embedding",
                        value(vec![0.1f64; crate::schema::EMBEDDING_DIMENSION]),
                    ),
                    (
                        "dimension",
                        value(crate::schema::EMBEDDING_DIMENSION as i64),
                    ),
                ],
            )
            .await
            .expect("seed an orphaned index row");

        let repaired = repository
            .rebuild_memory_fts()
            .await
            .expect("rebuild the search index");
        assert!(
            repaired >= 2,
            "the stale document and the orphaned row must both be repaired, got {repaired}"
        );
        let health = repository
            .memory_health(SCOPE)
            .await
            .expect("read memory health");
        assert_eq!(
            health.missing_from_index, 0,
            "the stale document was rewritten"
        );
        assert_eq!(health.orphaned_index, 0, "the orphaned row was removed");
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use crate::MemoryRepository;

    /// The bounded reconciliation retry used to end in `unreachable!`: a
    /// persistent conflict exited the loop and panicked. An always-conflicting
    /// update drives every attempt; the call must return the typed exhaustion
    /// error.
    #[tokio::test]
    async fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealMemoryStore {
            engine: engine.clone(),
            repository_owner: Some("retry-owner".into()),
        };
        engine
            .execute_with(
                "CREATE $id SET record_id = 'semantic-1', owner_id = $owner, \
                 scope = 'scope-a', subject = 'subject-a', content = 'content-a', \
                 state = 'active', created_at = time::now();",
                vec![
                    ("id", value(RecordId::new("memory_semantic", "semantic-1"))),
                    ("owner", value("retry-owner".to_string())),
                ],
            )
            .await
            .expect("seed the semantic row");
        engine
            .execute(
                "DEFINE EVENT IF NOT EXISTS injected_reconcile_conflict \
                 ON TABLE memory_semantic WHEN $event = 'UPDATE' \
                 THEN { THROW 'injected transaction conflict: can be retried'; };",
            )
            .await
            .expect("define the injecting event");
        let error = store
            .update_semantic_states(
                "scope-a",
                &[(
                    "semantic-1".to_owned(),
                    "active".to_owned(),
                    "superseded".to_owned(),
                    None,
                )],
                &[],
            )
            .await
            .expect_err("an exhausted retry returns an error");
        assert!(
            error
                .to_string()
                .contains("retry budget exhausted for semantic memory reconciliation"),
            "the terminal is a typed error, not a panic: {error}"
        );
    }
}

#[cfg(test)]
mod paged_list_tests {
    use super::*;
    use crate::MemoryRepository;

    const SEEDED: usize = 120;
    const PAGE: usize = 50;

    /// Walk a keyset query at a 50-row page size and prove the pages partition
    /// the seeded rows: exactly three pages, every key exactly once.
    async fn walk<T, F>(
        store: &SurrealMemoryStore,
        base: &str,
        key_column: &str,
        bindings: &[crate::engine::Param],
        key: F,
    ) where
        T: SurrealValue,
        F: Fn(&T) -> &str,
    {
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = store
                .memory_page(base, key_column, bindings, cursor.as_deref(), PAGE, &key)
                .await
                .expect("page loads");
            assert!(page.len() <= PAGE, "page {pages} exceeded the limit");
            pages += 1;
            seen.extend(page.iter().map(|row| key(row).to_owned()));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "{SEEDED} rows at {PAGE} per page is three pages");
        assert_eq!(seen.len(), SEEDED);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), SEEDED, "no row is returned by two pages");
    }

    /// Task 10: the memory list/profile scans used to read a whole family in
    /// one SELECT. Each now drains bounded record_id keyset pages.
    #[tokio::test]
    async fn memory_lists_and_profiles_are_paged_and_walk_every_row_once() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let mut store = SurrealMemoryStore::new(engine);
        store.repository_owner = Some("owner-a".to_owned());

        for n in 0..SEEDED {
            store
                .set_working(
                    &format!("working-{n:03}"),
                    "page",
                    "task-1",
                    &format!("key-{n:03}"),
                    "value",
                    None,
                )
                .await
                .expect("working row persists");
            store
                .insert_procedural(&crate::ProceduralRow {
                    id: format!("proc-{n:03}"),
                    scope: "page".into(),
                    skill_id: format!("skill-{n:03}"),
                    title: "title".into(),
                    steps: "[]".into(),
                    success_count: n as i64,
                    failure_count: 0,
                    created_at: "2026-01-01T00:00:00Z".into(),
                    updated_at: None,
                })
                .await
                .expect("procedural row persists");
            store
                .insert_prospective(&crate::ProspectiveRow {
                    id: format!("pros-{n:03}"),
                    scope: "page".into(),
                    intent: "intent".into(),
                    state: "pending".into(),
                    trigger: "{}".into(),
                    due_at: None,
                    created_at: format!("2026-01-01T00:00:{:02}Z", n % 60),
                    completed_at: None,
                })
                .await
                .expect("prospective row persists");
            let id = format!("proposal-{n:03}");
            let reason = "reason";
            let created_at = format!("2026-01-01T00:00:{:02}Z", n % 60);
            store
                .insert_pending_memory_proposal(&crate::PendingMemoryProposalRow {
                    id: id.clone(),
                    proposal_json: serde_json::json!({
                        "id": id,
                        "kind": "semantic",
                        "scope": "page",
                        "content": "content",
                        "summary": null,
                        "tags": [],
                        "confidence": 0.5,
                        "salience": 0.5,
                        "reason": reason,
                        "created_at": created_at,
                    })
                    .to_string(),
                    reason: reason.to_owned(),
                    created_at,
                })
                .await
                .expect("proposal persists");
            store
                .engine()
                .execute_with(
                    "CREATE type::record('memory_item', $id) CONTENT { record_id: $id, \
                     memory_type: 'semantic', scope: 'page', owner_id: 'owner-a', \
                     content: 'row', source_kind: 'chat', content_hash: $hash, \
                     confidence: 0.0, salience: 0.0, importance: 0.0, uncertainty: 0.0, \
                     created_at: time::now(), updated_at: time::now() };",
                    vec![
                        ("id", value(format!("item-{n:03}"))),
                        ("hash", value(format!("hash-{:02}", n % 40))),
                    ],
                )
                .await
                .expect("memory item persists");
        }

        walk::<WorkingRecord, _>(
            &store,
            "SELECT * FROM memory_working WHERE owner_id = $owner AND scope = $scope",
            "record_id",
            &[
                ("owner", value("owner-a".to_owned())),
                ("scope", value("page".to_owned())),
            ],
            |row| row.record_id.as_str(),
        )
        .await;
        walk::<ProceduralRecord, _>(
            &store,
            "SELECT * FROM memory_procedural WHERE owner_id = $owner AND scope = $scope",
            "record_id",
            &[
                ("owner", value("owner-a".to_owned())),
                ("scope", value("page".to_owned())),
            ],
            |row| row.record_id.as_str(),
        )
        .await;
        walk::<ProspectiveRecord, _>(
            &store,
            "SELECT * FROM memory_prospective WHERE owner_id = $owner AND scope = $scope",
            "record_id",
            &[
                ("owner", value("owner-a".to_owned())),
                ("scope", value("page".to_owned())),
            ],
            |row| row.record_id.as_str(),
        )
        .await;
        walk::<PendingProposalRecord, _>(
            &store,
            "SELECT * FROM memory_proposal WHERE owner_id = $owner AND proposal_json != NONE",
            "proposal_id",
            &[("owner", value("owner-a".to_owned()))],
            |row| row.proposal_id.as_str(),
        )
        .await;
        walk::<MemoryProfileRecord, _>(
            &store,
            "SELECT record_id, memory_type, source_kind, created_at FROM memory_item \
             WHERE owner_id = $owner AND scope = $scope AND state = 'active'",
            "record_id",
            &[
                ("owner", value("owner-a".to_owned())),
                ("scope", value("page".to_owned())),
            ],
            |row| row.record_id.as_str(),
        )
        .await;
        walk::<MemoryProfileRecord, _>(
            &store,
            "SELECT record_id, memory_type, source_kind, created_at FROM memory_item \
             WHERE owner_id = $owner AND scope = $scope AND source_kind != NONE",
            "record_id",
            &[
                ("owner", value("owner-a".to_owned())),
                ("scope", value("page".to_owned())),
            ],
            |row| row.record_id.as_str(),
        )
        .await;

        // Every public list still returns the whole family exactly once.
        assert_eq!(
            store
                .list_working("page")
                .await
                .expect("working list")
                .len(),
            SEEDED
        );
        assert_eq!(
            store
                .list_procedural("page")
                .await
                .expect("procedural list")
                .len(),
            SEEDED
        );
        assert_eq!(
            store
                .list_prospective("page")
                .await
                .expect("prospective list")
                .len(),
            SEEDED
        );
        assert_eq!(
            store
                .list_pending_memory_proposals()
                .await
                .expect("proposal list")
                .len(),
            SEEDED
        );
        let ages = store.memory_age_profile("page").await.expect("age profile");
        assert_eq!(
            ages.iter().map(|age| age.count).sum::<usize>(),
            SEEDED,
            "every active row is profiled once"
        );

        // 40 hashes x 3 rows: the duplicate scan must see all 120 rows and
        // remove exactly two per group, so a missed or repeated page changes
        // the count.
        assert_eq!(
            store
                .prune_duplicate_memories()
                .await
                .expect("duplicate scan"),
            80
        );
    }
}
