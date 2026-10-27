//! Storage for the typed agent-memory system.
//!
//! The record itself lives in `memory_items` (see `crate::store`), so there is exactly
//! one record store. This module owns everything around it: the full-text index used by
//! hybrid retrieval, the knowledge-graph edges, the privacy-controlled preferences, the
//! conversation summaries, the detected conflicts, and the per-type retention policy.

use phoenix_core::{PhoenixError, Result};
use rusqlite::params;
use rusqlite::params_from_iter;
use rusqlite::types::Value as SqlValue;
use rusqlite::OptionalExtension;

use crate::store::{MemoryRow, Store};

/// One edge of the memory knowledge graph.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryRelationRow {
    pub id: String,
    pub from_id: String,
    pub to_id: String,
    pub relation: String,
    pub weight: f64,
    pub metadata: String,
    /// When the edge started holding.
    pub valid_from: Option<String>,
    /// When the edge stopped holding.
    pub valid_to: Option<String>,
    pub created_at: String,
}

/// One user preference, with its privacy controls.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryPreferenceRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub key: String,
    pub value: String,
    pub category: String,
    pub sensitivity: String,
    pub consent: String,
    pub confidence: f64,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
}

/// One compressed context summary.
#[derive(Debug, Clone, PartialEq)]
pub struct MemorySummaryRow {
    pub id: String,
    pub scope: String,
    pub thread_id: Option<String>,
    pub kind: String,
    pub content: String,
    pub covers_from: Option<String>,
    pub covers_to: Option<String>,
    pub message_count: i64,
    pub source_ids: String,
    pub created_at: String,
}

/// One detected contradiction between two records.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryConflictRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: Option<String>,
    pub record_a: String,
    pub record_b: String,
    pub detail: String,
    pub status: String,
    pub resolution: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// The retention policy for one memory type.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryLifecycleRow {
    pub kind: String,
    pub retention_days: i64,
    pub max_items: i64,
    pub decay: f64,
    pub updated_at: String,
}

/// A bounded filter for listing records.
#[derive(Debug, Clone, Default)]
pub struct MemoryRecordFilter {
    /// Restrict to one memory type.
    pub kind: Option<String>,
    /// Exclude memory types from ordinary policy-aware reads.
    pub excluded_kinds: Vec<String>,
    /// Restrict to one scope.
    pub scope: Option<String>,
    /// Restrict to one agent.
    pub agent_id: Option<String>,
    /// Restrict to one lifecycle state.
    pub state: Option<String>,
    /// Restrict to records that are active, not superseded, and not expired.
    pub live_only: bool,
    /// Only records that were valid at this instant.
    pub valid_at: Option<String>,
    /// Only records whose content or tags contain this text.
    pub contains: Option<String>,
}

impl MemoryRecordFilter {
    pub fn scoped(scope: impl Into<String>) -> Self {
        MemoryRecordFilter {
            scope: Some(scope.into()),
            ..MemoryRecordFilter::default()
        }
    }

    pub fn of_kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = Some(kind.into());
        self
    }
}

/// A candidate produced by the lexical half of hybrid retrieval.
#[derive(Debug, Clone, PartialEq)]
pub struct LexicalHit {
    pub record_id: String,
    /// A positive score; larger is a better match.
    pub score: f64,
}

/// A record together with its stored vector.
#[derive(Debug, Clone)]
pub struct VectorCandidate {
    pub row: MemoryRow,
    pub embedding: Vec<f32>,
    pub embedding_dim: i64,
    pub embedding_model: Option<String>,
}

/// A candidate returned by a backend's native hybrid recall engine.
#[derive(Debug, Clone)]
pub struct NativeMemoryHit {
    pub row: MemoryRow,
    pub fusion: f64,
    pub lexical_rank: Option<usize>,
    pub vector_rank: Option<usize>,
}

/// Read a `f32` vector back from its little-endian byte form.
pub fn decode_embedding(bytes: &[u8], dim: i64) -> Option<Vec<f32>> {
    if dim <= 0 {
        return None;
    }
    let expected = dim as usize * std::mem::size_of::<f32>();
    if bytes.len() < expected {
        return None;
    }
    let mut vector = Vec::with_capacity(dim as usize);
    for chunk in bytes[..expected].chunks_exact(4) {
        let value = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !value.is_finite() {
            return None;
        }
        vector.push(value);
    }
    Some(vector)
}

/// Encode a `f32` vector for storage.
pub fn encode_embedding(vector: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Cosine similarity between two equal-length vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() || a.len() > 8192 {
        return 0.0;
    }
    if a.iter().chain(b).any(|value| !value.is_finite()) {
        return 0.0;
    }
    let dot: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| f64::from(*x) * f64::from(*y))
        .sum();
    let na: f64 = a
        .iter()
        .map(|value| f64::from(*value).powi(2))
        .sum::<f64>()
        .sqrt();
    let nb: f64 = b
        .iter()
        .map(|value| f64::from(*value).powi(2))
        .sum::<f64>()
        .sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        (dot / (na * nb)).clamp(-1.0, 1.0)
    }
}

/// The mutable fields of a record.
///
/// A field left as `None` is not changed. A patch keeps the update call sites small
/// and makes it obvious which fields an operation is allowed to touch.
#[derive(Debug, Clone, Default)]
pub struct MemoryRecordPatch {
    pub content: Option<String>,
    pub summary: Option<String>,
    pub confidence: Option<f64>,
    pub salience: Option<f64>,
    pub importance: Option<f64>,
    pub uncertainty: Option<f64>,
    /// `active` | `superseded` | `refuted` | `expired` | `deleted`.
    pub state: Option<String>,
    pub expires_at: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub affect_valence: Option<f64>,
    pub affect_arousal: Option<f64>,
}

impl MemoryRecordPatch {
    /// A patch that only changes the lifecycle state.
    pub fn with_state(state: &str) -> Self {
        MemoryRecordPatch {
            state: Some(state.to_string()),
            ..MemoryRecordPatch::default()
        }
    }
}

/// The affect of a record: its emotional tone and how strongly it is felt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryAffect {
    /// The tone, in `[-1, 1]`. Negative is unpleasant.
    pub valence: f64,
    /// The intensity, in `[0, 1]`.
    pub arousal: f64,
}

impl Default for MemoryAffect {
    fn default() -> Self {
        MemoryAffect {
            valence: 0.0,
            arousal: 0.0,
        }
    }
}

/// Write the structured projection of a cognitive-tier record.
///
/// The five cognitive tiers have their own tables with their own extra columns. Those
/// tables are *projections* of the unified record, not a second source of truth: they
/// are written in the same transaction as the record, so the two can never disagree.
///
/// The mapping is deliberate and simple:
///
/// | Tier | Projection |
/// |---|---|
/// | `episodic` | the trace is the provenance chain, the outcome is the summary, the strength is the salience |
/// | `semantic` | the subject is the key (or the leading words), the state is `asserted`, the sources are the provenance references |
/// | `procedural` | the skill is the key, the title is the summary, the steps are the content split on its lines |
/// | `working` | the task is the part of the key before `:`, the key is the whole key, the value is the content |
/// | `prospective` | the intent is the content, the trigger is the provenance chain |
fn write_tier_projection_in_conn(tx: &rusqlite::Transaction<'_>, row: &MemoryRow) -> Result<()> {
    let sources: Vec<serde_json::Value> =
        serde_json::from_str::<serde_json::Value>(row.provenance.as_deref().unwrap_or("{}"))
            .ok()
            .and_then(|value| {
                value
                    .get("sources")
                    .and_then(|sources| serde_json::from_value(sources.clone()).ok())
            })
            .unwrap_or_default();
    let source_refs: Vec<String> = sources
        .iter()
        .filter_map(|source| {
            source
                .get("reference")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        })
        .collect();
    let sources_json = serde_json::to_string(&source_refs).unwrap_or_else(|_| "[]".into());
    let provenance_json = row.provenance.clone().unwrap_or_else(|| "{}".into());

    match row.kind.as_str() {
        "episodic" => {
            tx.execute(
                "INSERT INTO memory_episodic(id, scope, trace, content, outcome, strength, sources, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    row.id,
                    row.scope,
                    provenance_json,
                    row.content,
                    row.summary,
                    row.salience,
                    sources_json,
                    row.created_at,
                    row.expires_at
                ],
            )
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        }
        "semantic" | "declarative" => {
            let subject = row
                .memory_key
                .clone()
                .unwrap_or_else(|| leading_words(&row.content, 3));
            tx.execute(
                "INSERT INTO memory_semantic(id, scope, subject, predicate, object, content, state, confidence, sources, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'asserted', ?7, ?8, ?9, ?10)",
                params![
                    row.id,
                    row.scope,
                    subject,
                    Option::<String>::None,
                    Option::<String>::None,
                    row.content,
                    row.confidence,
                    sources_json,
                    row.created_at,
                    row.updated_at
                ],
            )
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        }
        "procedural" => {
            let skill_id = row.memory_key.clone().unwrap_or_else(|| {
                leading_words(&row.summary.as_deref().unwrap_or(&row.content), 4).replace(' ', "-")
            });
            let title = row
                .summary
                .clone()
                .unwrap_or_else(|| leading_words(&row.content, 8));
            let steps = serde_json::to_string(
                &row.content
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<&str>>(),
            )
            .unwrap_or_else(|_| "[]".into());
            tx.execute(
                "INSERT INTO memory_procedural(id, scope, skill_id, title, steps, success_count, failure_count, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(scope, skill_id) DO UPDATE SET
                     title = excluded.title,
                     steps = excluded.steps,
                     success_count = excluded.success_count,
                     failure_count = excluded.failure_count,
                     updated_at = excluded.updated_at",
                params![
                    row.id,
                    row.scope,
                    skill_id,
                    title,
                    steps,
                    row.success_count,
                    row.failure_count,
                    row.created_at,
                    row.updated_at
                ],
            )
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        }
        "working" => {
            let key = row
                .memory_key
                .clone()
                .unwrap_or_else(|| leading_words(&row.content, 3).replace(' ', "-"));
            let task_id = key
                .split_once(':')
                .map(|(task, _)| task.to_string())
                .unwrap_or_else(|| "default".to_string());
            tx.execute(
                "INSERT INTO memory_working(id, scope, task_id, key, value, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(scope, task_id, key) DO UPDATE SET
                     value = excluded.value,
                     expires_at = excluded.expires_at",
                params![
                    row.id,
                    row.scope,
                    task_id,
                    key,
                    row.content,
                    row.created_at,
                    row.expires_at
                ],
            )
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        }
        "prospective" => {
            tx.execute(
                "INSERT INTO memory_prospective(id, scope, intent, state, trigger, due_at, created_at, completed_at)
                 VALUES (?1, ?2, ?3, 'pending', ?4, ?5, ?6, ?7)",
                params![
                    row.id,
                    row.scope,
                    row.content,
                    provenance_json,
                    row.valid_to,
                    row.created_at,
                    Option::<String>::None
                ],
            )
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        }
        _ => {}
    }
    Ok(())
}

/// The leading significant words of a text.
fn leading_words(text: &str, count: usize) -> String {
    const STOP: &[&str] = &[
        "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "has", "have", "in",
        "is", "it", "its", "of", "on", "or", "that", "the", "this", "to", "was", "were", "will",
        "with", "not", "no",
    ];
    text.split(|character: char| !character.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() >= 2)
        .filter(|word| !STOP.contains(&word.as_str()))
        .take(count)
        .collect::<Vec<_>>()
        .join(" ")
}

impl Store {
    // ---- typed records -----------------------------------------------------
    /// Insert a typed record and index it for lexical retrieval, atomically.
    ///
    /// The record, its full-text entry and — for the five cognitive tiers — its
    /// structured projection are written in one transaction. A record that exists but
    /// cannot be found by keyword search is a silent hole in the memory, and a record
    /// whose projection disagrees with it is a memory that lies twice.
    pub async fn insert_memory_record(&self, row: &MemoryRow, index_body: &str) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        let index_body = index_body.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                crate::store::insert_memory_in_conn(&tx, &row)?;
                tx.execute(
                    "INSERT INTO memory_fts (record_id, body) VALUES (?1, ?2)",
                    params![row.id, index_body],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                write_tier_projection_in_conn(&tx, &row)?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List records that match a filter, newest first.
    pub async fn list_memory_records(
        &self,
        filter: &MemoryRecordFilter,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let pool = self.pool.clone();
        let filter = filter.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut clauses: Vec<String> = Vec::new();
                let mut values: Vec<rusqlite::types::Value> = Vec::new();
                let mut index = 1usize;
                if let Some(kind) = &filter.kind {
                    clauses.push(format!("kind = ?{index}"));
                    values.push(kind.clone().into());
                    index += 1;
                }
                if !filter.excluded_kinds.is_empty() {
                    let placeholders = filter
                        .excluded_kinds
                        .iter()
                        .map(|kind| {
                            let placeholder = format!("?{index}");
                            values.push(kind.clone().into());
                            index += 1;
                            placeholder
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    clauses.push(format!("kind NOT IN ({placeholders})"));
                }
                if let Some(scope) = &filter.scope {
                    clauses.push(format!("scope = ?{index}"));
                    values.push(scope.clone().into());
                    index += 1;
                }
                if let Some(agent_id) = &filter.agent_id {
                    clauses.push(format!("agent_id = ?{index}"));
                    values.push(agent_id.clone().into());
                    index += 1;
                }
                if let Some(state) = &filter.state {
                    clauses.push(format!("state = ?{index}"));
                    values.push(state.clone().into());
                    index += 1;
                }
                if filter.live_only {
                    clauses.push(
                        "state = 'active' AND (expires_at IS NULL OR julianday(expires_at) > julianday('now')) AND superseded_by IS NULL"
                            .to_string(),
                    );
                }
                if let Some(valid_at) = &filter.valid_at {
                    clauses.push(format!(
                        "(valid_from IS NULL OR valid_from <= ?{index}) AND (valid_to IS NULL OR valid_to > ?{index})"
                    ));
                    values.push(valid_at.clone().into());
                    index += 1;
                }
                if let Some(contains) = &filter.contains {
                    let pattern = format!(
                        "%{}%",
                        contains
                            .replace('\\', "\\\\")
                            .replace('%', "\\%")
                            .replace('_', "\\_")
                    );
                    clauses.push(format!(
                        "(content LIKE ?{index} ESCAPE '\\' OR tags LIKE ?{index} ESCAPE '\\')"
                    ));
                    values.push(pattern.into());
                    index += 1;
                }
                let where_clause = if clauses.is_empty() {
                    String::new()
                } else {
                    format!("WHERE {}", clauses.join(" AND "))
                };
                values.push((limit.clamp(1, 2_000) as i64).into());
                let sql = format!(
                    "SELECT {} FROM memory_items {} ORDER BY importance DESC, salience DESC, updated_at DESC LIMIT ?{}",
                    crate::store::MEMORY_ITEM_COLUMNS,
                    where_clause,
                    index
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                        MemoryRow::from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the live records of one type in one scope.
    pub async fn count_memory_records(&self, kind: &str, scope: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let kind = kind.to_string();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM memory_items WHERE kind = ?1 AND scope = ?2 AND state = 'active'",
                        params![kind, scope],
                        |row| row.get::<_, i64>(0),
                    )
                    .map(|value| value.max(0) as usize)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the live records of every type in one scope.
    pub async fn count_memory_records_by_kind(&self, scope: &str) -> Result<Vec<(String, usize)>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT kind, COUNT(*) FROM memory_items WHERE scope = ?1 AND state = 'active' GROUP BY kind ORDER BY kind",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![scope], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update the mutable fields of a record.
    pub async fn update_memory_record(&self, id: &str, patch: &MemoryRecordPatch) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let patch = patch.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_items SET
                             content = COALESCE(?2, content),
                             summary = COALESCE(?3, summary),
                             confidence = COALESCE(?4, confidence),
                             salience = COALESCE(?5, salience),
                             importance = COALESCE(?6, importance),
                             uncertainty = COALESCE(?7, uncertainty),
                             state = COALESCE(?8, state),
                             expires_at = COALESCE(?9, expires_at),
                             valid_from = COALESCE(?10, valid_from),
                             valid_to = COALESCE(?11, valid_to),
                             affect_valence = COALESCE(?12, affect_valence),
                             affect_arousal = COALESCE(?13, affect_arousal),
                             updated_at = ?14
                         WHERE id = ?1",
                        params![
                            id,
                            patch.content,
                            patch.summary,
                            patch.confidence,
                            patch.salience,
                            patch.importance,
                            patch.uncertainty,
                            patch.state,
                            patch.expires_at,
                            patch.valid_from,
                            patch.valid_to,
                            patch.affect_valence,
                            patch.affect_arousal,
                            chrono::Utc::now().to_rfc3339(),
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record that a memory was used.
    ///
    /// Reinforcement is what keeps a memory alive: it raises the record's importance,
    /// counts the use and resets the decay clock. A memory that is never used is
    /// allowed to fade.
    pub async fn reinforce_memory_record(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_items SET
                             last_reinforced_at = ?2,
                             accessed_at = ?2,
                             access_count = access_count + 1,
                             importance = MIN(1.0, importance + 0.05),
                             updated_at = ?2
                         WHERE id = ?1",
                        params![id, chrono::Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the outcome of following a procedure.
    ///
    /// A procedure that keeps failing should lose confidence, and one that keeps
    /// working should gain it. The counters are the evidence for both.
    pub async fn record_procedure_outcome(&self, id: &str, success: bool) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_items SET
                             success_count = success_count + ?2,
                             failure_count = failure_count + ?3,
                             confidence = MAX(0.0, MIN(1.0, confidence + ?4)),
                             last_reinforced_at = ?5,
                             accessed_at = ?5,
                             access_count = access_count + 1,
                             updated_at = ?5
                         WHERE id = ?1",
                        params![
                            id,
                            i64::from(success),
                            i64::from(!success),
                            if success { 0.05 } else { -0.1 },
                            chrono::Utc::now().to_rfc3339(),
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a record as superseded by another one.
    pub async fn supersede_memory_record(&self, id: &str, superseded_by: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let superseded_by = superseded_by.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_items SET state = 'superseded', superseded_by = ?2, updated_at = ?3 WHERE id = ?1",
                        params![id, superseded_by, chrono::Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record that a record was retrieved, so recency and frequency can be scored.
    pub async fn touch_memory_record(&self, id: &str) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE memory_items SET accessed_at = ?2, access_count = access_count + 1 WHERE id = ?1",
                        params![id, chrono::Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store the vector used by the semantic half of hybrid retrieval.
    pub async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let bytes = encode_embedding(embedding);
        let dim = embedding.len() as i64;
        let model = model.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE memory_items SET embedding = ?2, embedding_dim = ?3, embedding_model = ?4 WHERE id = ?1",
                        params![id, bytes, dim, model],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a record together with its lexical index entry and its graph edges.
    pub async fn delete_memory_record(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute("DELETE FROM memory_fts WHERE record_id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "DELETE FROM memory_relations WHERE from_id = ?1 OR to_id = ?1",
                    params![id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                // The tier projections are removed with the record: a projection that
                // outlives its record is a memory that lies twice.
                for table in [
                    "memory_episodic",
                    "memory_semantic",
                    "memory_procedural",
                    "memory_working",
                    "memory_prospective",
                ] {
                    tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                let changed = tx
                    .execute("DELETE FROM memory_items WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- lexical retrieval -------------------------------------------------

    /// Search the full-text index.
    ///
    /// The match expression is built from quoted terms, so a user query can never be
    /// interpreted as FTS5 syntax. FTS5's `bm25` returns a negative score where more
    /// negative is better; it is flipped here so callers always see "larger is better".
    pub async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<LexicalHit>> {
        if match_expression.trim().is_empty() {
            return Ok(Vec::new());
        }
        let pool = self.pool.clone();
        let match_expression = match_expression.to_string();
        let scope = scope.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = match scope {
                    Some(_) => {
                        "SELECT f.record_id, bm25(memory_fts) FROM memory_fts f
                         JOIN memory_items m ON m.id = f.record_id
                         WHERE memory_fts MATCH ?1 AND m.scope = ?2 AND m.state = 'active'
                         ORDER BY bm25(memory_fts) LIMIT ?3"
                    }
                    None => {
                        "SELECT f.record_id, bm25(memory_fts) FROM memory_fts f
                         JOIN memory_items m ON m.id = f.record_id
                         WHERE memory_fts MATCH ?1 AND m.state = 'active'
                         ORDER BY bm25(memory_fts) LIMIT ?2"
                    }
                };
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| {
                    Ok(LexicalHit {
                        record_id: row.get(0)?,
                        score: -row.get::<_, f64>(1)?,
                    })
                };
                let rows = match &scope {
                    Some(scope) => statement
                        .query_map(
                            params![match_expression, scope, limit.clamp(1, 500) as i64],
                            map,
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    None => statement
                        .query_map(params![match_expression, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                };
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace the full-text entry of a record.
    pub async fn update_memory_fts(&self, record_id: &str, body: &str) -> Result<()> {
        let pool = self.pool.clone();
        let record_id = record_id.to_string();
        let body = body.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "DELETE FROM memory_fts WHERE record_id = ?1",
                        params![record_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .execute(
                        "INSERT INTO memory_fts (record_id, body) VALUES (?1, ?2)",
                        params![record_id, body],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove the full-text entry of a record.
    ///
    /// The index can drift from the records — a record whose content changed without
    /// its entry being rewritten, or an entry left behind by a deleted record. The
    /// health report looks for exactly that, and this is how it is repaired.
    pub async fn delete_memory_fts(&self, record_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let record_id = record_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "DELETE FROM memory_fts WHERE record_id = ?1",
                        params![record_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Rebuild the full-text entry of one record.
    ///
    /// A targeted repair is cheaper than a full rebuild: a store with one drifted
    /// record should not pay to re-index every record it holds.
    pub async fn reindex_memory_record(&self, record_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let record_id = record_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let row = connection
                    .query_row(
                        "SELECT content, summary, tags FROM memory_items WHERE id = ?1",
                        params![record_id],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, Option<String>>(1)?,
                                row.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let Some((content, summary, tags)) = row else {
                    // The record is gone; so is its index entry.
                    connection
                        .execute(
                            "DELETE FROM memory_fts WHERE record_id = ?1",
                            params![record_id],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(false);
                };
                let body = format!("{content} {} {tags}", summary.unwrap_or_default());
                connection
                    .execute(
                        "DELETE FROM memory_fts WHERE record_id = ?1",
                        params![record_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .execute(
                        "INSERT INTO memory_fts (record_id, body) VALUES (?1, ?2)",
                        params![record_id, body],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Rebuild the full-text index from the record table.
    pub async fn rebuild_memory_fts(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute("DELETE FROM memory_fts", [])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut statement = connection
                    .prepare("SELECT id, content, summary, tags FROM memory_items")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut indexed = 0usize;
                for row in rows {
                    let (id, content, summary, tags) =
                        row.map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let body = format!("{content} {} {}", summary.unwrap_or_default(), tags);
                    connection
                        .execute(
                            "INSERT INTO memory_fts (record_id, body) VALUES (?1, ?2)",
                            params![id, body],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    indexed += 1;
                }
                Ok(indexed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- vector candidates -------------------------------------------------

    /// Load the records in a scope that carry a vector, for the semantic half of
    /// hybrid retrieval.
    pub async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> Result<Vec<VectorCandidate>> {
        let pool = self.pool.clone();
        let scope = scope.map(str::to_string);
        let kinds = kinds.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut clauses: Vec<String> =
                    vec!["embedding IS NOT NULL".into(), "state = 'active'".into()];
                let mut values: Vec<rusqlite::types::Value> = Vec::new();
                let mut index = 1usize;
                if let Some(scope) = &scope {
                    clauses.push(format!("scope = ?{index}"));
                    values.push(scope.clone().into());
                    index += 1;
                }
                if !kinds.is_empty() {
                    let placeholders = kinds
                        .iter()
                        .enumerate()
                        .map(|(offset, _)| format!("?{}", index + offset))
                        .collect::<Vec<_>>()
                        .join(", ");
                    clauses.push(format!("kind IN ({placeholders})"));
                    for kind in &kinds {
                        values.push(kind.clone().into());
                    }
                    index += kinds.len();
                }
                values.push((limit.clamp(1, 5_000) as i64).into());
                let sql = format!(
                    "SELECT {} FROM memory_items WHERE {} ORDER BY updated_at DESC LIMIT ?{}",
                    crate::store::MEMORY_ITEM_COLUMNS,
                    clauses.join(" AND "),
                    index
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                        let row = MemoryRow::from_row(row)?;
                        let bytes = row.embedding.clone().unwrap_or_default();
                        let dim = row.embedding_dim.unwrap_or(0);
                        Ok((row, bytes, dim))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut candidates = Vec::new();
                for row in rows {
                    let (row, bytes, dim) =
                        row.map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if let Some(embedding) = decode_embedding(&bytes, dim) {
                        candidates.push(VectorCandidate {
                            embedding_model: row.embedding_model.clone(),
                            row,
                            embedding,
                            embedding_dim: dim,
                        });
                    }
                }
                Ok(candidates)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- knowledge graph ---------------------------------------------------

    /// Insert one edge of the knowledge graph.
    pub async fn insert_memory_relation(&self, row: &MemoryRelationRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_relations (id, from_id, to_id, relation, weight, metadata, valid_from, valid_to, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            row.id,
                            row.from_id,
                            row.to_id,
                            row.relation,
                            row.weight,
                            row.metadata,
                            row.valid_from,
                            row.valid_to,
                            row.created_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the edges leaving a record.
    pub async fn list_memory_relations(&self, from_id: &str) -> Result<Vec<MemoryRelationRow>> {
        self.list_memory_relations_at(from_id, None).await
    }

    /// List the edges leaving a record that hold at a given instant.
    ///
    /// An edge with no validity interval always holds. An edge whose interval has
    /// passed is history, and a recall that only asks about the present must not
    /// follow it.
    pub async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> Result<Vec<MemoryRelationRow>> {
        let pool = self.pool.clone();
        let from_id = from_id.to_string();
        let valid_at = valid_at.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = "SELECT id, from_id, to_id, relation, weight, metadata, valid_from, valid_to, created_at
                         FROM memory_relations WHERE from_id = ?1
                           AND (?2 IS NULL
                                OR ((valid_from IS NULL OR valid_from <= ?2)
                                    AND (valid_to IS NULL OR valid_to > ?2)))
                         ORDER BY weight DESC, created_at DESC";
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| {
                    Ok(MemoryRelationRow {
                        id: row.get(0)?,
                        from_id: row.get(1)?,
                        to_id: row.get(2)?,
                        relation: row.get(3)?,
                        weight: row.get(4)?,
                        metadata: row.get(5)?,
                        valid_from: row.get(6)?,
                        valid_to: row.get(7)?,
                        created_at: row.get(8)?,
                    })
                };
                let rows = statement
                    .query_map(params![from_id, valid_at], map)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List every edge that points at a record.
    pub async fn list_incoming_memory_relations(
        &self,
        to_id: &str,
    ) -> Result<Vec<MemoryRelationRow>> {
        let pool = self.pool.clone();
        let to_id = to_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, from_id, to_id, relation, weight, metadata, valid_from, valid_to, created_at
                         FROM memory_relations WHERE to_id = ?1 ORDER BY weight DESC, created_at DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![to_id], |row| {
                        Ok(MemoryRelationRow {
                            id: row.get(0)?,
                            from_id: row.get(1)?,
                            to_id: row.get(2)?,
                            relation: row.get(3)?,
                            weight: row.get(4)?,
                            metadata: row.get(5)?,
                            valid_from: row.get(6)?,
                            valid_to: row.get(7)?,
                            created_at: row.get(8)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- preferences -------------------------------------------------------

    /// Insert or replace a preference. The unique key is `(scope, subject, key)`.
    pub async fn upsert_memory_preference(&self, row: &MemoryPreferenceRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_preferences
                             (id, scope, subject, key, value, category, sensitivity, consent,
                              confidence, source_kind, source_ref, created_at, updated_at, expires_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                         ON CONFLICT(scope, subject, key) DO UPDATE SET
                             value = excluded.value,
                             category = excluded.category,
                             sensitivity = excluded.sensitivity,
                             consent = excluded.consent,
                             confidence = excluded.confidence,
                             source_kind = excluded.source_kind,
                             source_ref = excluded.source_ref,
                             updated_at = excluded.updated_at,
                             expires_at = excluded.expires_at",
                        params![
                            row.id,
                            row.scope,
                            row.subject,
                            row.key,
                            row.value,
                            row.category,
                            row.sensitivity,
                            row.consent,
                            row.confidence,
                            row.source_kind,
                            row.source_ref,
                            row.created_at,
                            row.updated_at,
                            row.expires_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the preferences of a scope, optionally for one subject.
    pub async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> Result<Vec<MemoryPreferenceRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let subject = subject.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = match &subject {
                    Some(_) => {
                        "SELECT id, scope, subject, key, value, category, sensitivity, consent,
                                confidence, source_kind, source_ref, created_at, updated_at, expires_at
                         FROM memory_preferences WHERE scope = ?1 AND subject = ?2
                         ORDER BY subject, key"
                    }
                    None => {
                        "SELECT id, scope, subject, key, value, category, sensitivity, consent,
                                confidence, source_kind, source_ref, created_at, updated_at, expires_at
                         FROM memory_preferences WHERE scope = ?1 ORDER BY subject, key"
                    }
                };
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| {
                    Ok(MemoryPreferenceRow {
                        id: row.get(0)?,
                        scope: row.get(1)?,
                        subject: row.get(2)?,
                        key: row.get(3)?,
                        value: row.get(4)?,
                        category: row.get(5)?,
                        sensitivity: row.get(6)?,
                        consent: row.get(7)?,
                        confidence: row.get(8)?,
                        source_kind: row.get(9)?,
                        source_ref: row.get(10)?,
                        created_at: row.get(11)?,
                        updated_at: row.get(12)?,
                        expires_at: row.get(13)?,
                    })
                };
                let rows = match &subject {
                    Some(subject) => statement
                        .query_map(params![scope, subject], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    None => statement
                        .query_map(params![scope], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                };
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove one preference.
    pub async fn delete_memory_preference(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute("DELETE FROM memory_preferences WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- summaries ---------------------------------------------------------

    /// Insert one compressed-context summary.
    pub async fn insert_memory_summary(&self, row: &MemorySummaryRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_summaries
                             (id, scope, thread_id, kind, content, covers_from, covers_to,
                              message_count, source_ids, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![
                            row.id,
                            row.scope,
                            row.thread_id,
                            row.kind,
                            row.content,
                            row.covers_from,
                            row.covers_to,
                            row.message_count,
                            row.source_ids,
                            row.created_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the summaries of a scope, newest first.
    pub async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySummaryRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let thread_id = thread_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = match &thread_id {
                    Some(_) => {
                        "SELECT id, scope, thread_id, kind, content, covers_from, covers_to,
                                message_count, source_ids, created_at
                         FROM memory_summaries WHERE scope = ?1 AND thread_id = ?2
                         ORDER BY created_at DESC LIMIT ?3"
                    }
                    None => {
                        "SELECT id, scope, thread_id, kind, content, covers_from, covers_to,
                                message_count, source_ids, created_at
                         FROM memory_summaries WHERE scope = ?1
                         ORDER BY created_at DESC LIMIT ?2"
                    }
                };
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| {
                    Ok(MemorySummaryRow {
                        id: row.get(0)?,
                        scope: row.get(1)?,
                        thread_id: row.get(2)?,
                        kind: row.get(3)?,
                        content: row.get(4)?,
                        covers_from: row.get(5)?,
                        covers_to: row.get(6)?,
                        message_count: row.get(7)?,
                        source_ids: row.get(8)?,
                        created_at: row.get(9)?,
                    })
                };
                let rows = match &thread_id {
                    Some(thread_id) => statement
                        .query_map(params![scope, thread_id, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    None => statement
                        .query_map(params![scope, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                };
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- conflicts ---------------------------------------------------------

    /// Insert a detected conflict.
    pub async fn insert_memory_conflict(&self, row: &MemoryConflictRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_conflicts
                             (id, scope, subject, predicate, record_a, record_b, detail, status,
                              resolution, created_at, resolved_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        params![
                            row.id,
                            row.scope,
                            row.subject,
                            row.predicate,
                            row.record_a,
                            row.record_b,
                            row.detail,
                            row.status,
                            row.resolution,
                            row.created_at,
                            row.resolved_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the conflicts of a scope.
    pub async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryConflictRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let status = status.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = match &status {
                    Some(_) => {
                        "SELECT id, scope, subject, predicate, record_a, record_b, detail, status,
                                resolution, created_at, resolved_at
                         FROM memory_conflicts WHERE scope = ?1 AND status = ?2
                         ORDER BY created_at DESC LIMIT ?3"
                    }
                    None => {
                        "SELECT id, scope, subject, predicate, record_a, record_b, detail, status,
                                resolution, created_at, resolved_at
                         FROM memory_conflicts WHERE scope = ?1
                         ORDER BY created_at DESC LIMIT ?2"
                    }
                };
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| {
                    Ok(MemoryConflictRow {
                        id: row.get(0)?,
                        scope: row.get(1)?,
                        subject: row.get(2)?,
                        predicate: row.get(3)?,
                        record_a: row.get(4)?,
                        record_b: row.get(5)?,
                        detail: row.get(6)?,
                        status: row.get(7)?,
                        resolution: row.get(8)?,
                        created_at: row.get(9)?,
                        resolved_at: row.get(10)?,
                    })
                };
                let rows = match &status {
                    Some(status) => statement
                        .query_map(params![scope, status, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    None => statement
                        .query_map(params![scope, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                };
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Resolve a conflict and record how it was resolved.
    pub async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.to_string();
        let resolution = resolution.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_conflicts SET status = ?2, resolution = ?3, resolved_at = ?4
                         WHERE id = ?1 AND status = 'open'",
                        params![id, status, resolution, chrono::Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- lifecycle policy --------------------------------------------------

    /// Read the per-type retention policy.
    pub async fn list_memory_lifecycle(&self) -> Result<Vec<MemoryLifecycleRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT kind, retention_days, max_items, decay, updated_at
                         FROM memory_lifecycle ORDER BY kind",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        Ok(MemoryLifecycleRow {
                            kind: row.get(0)?,
                            retention_days: row.get(1)?,
                            max_items: row.get(2)?,
                            decay: row.get(3)?,
                            updated_at: row.get(4)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Write the retention policy for one type.
    pub async fn upsert_memory_lifecycle(&self, row: &MemoryLifecycleRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_lifecycle (kind, retention_days, max_items, decay, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT(kind) DO UPDATE SET
                             retention_days = excluded.retention_days,
                             max_items = excluded.max_items,
                             decay = excluded.decay,
                             updated_at = excluded.updated_at",
                        params![
                            row.kind,
                            row.retention_days,
                            row.max_items,
                            row.decay,
                            row.updated_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Expire the records whose retention window has passed. Expired records are marked,
    /// not deleted, so their provenance stays intact.
    pub async fn expire_memory_records(&self) -> Result<usize> {
        let pool = self.pool.clone();
        let now = chrono::Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE memory_items SET state = 'expired', updated_at = ?1
                         WHERE state = 'active' AND expires_at IS NOT NULL
                           AND (julianday(expires_at) IS NULL OR julianday(expires_at) <= julianday(?1))",
                        params![now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The records of one type in one scope, oldest first, ready to be trimmed when the
    /// type's item cap is exceeded.
    pub async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let pool = self.pool.clone();
        let kind = kind.to_string();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {} FROM memory_items
                     WHERE kind = ?1 AND scope = ?2 AND state = 'active'
                     ORDER BY importance ASC, salience ASC, created_at ASC LIMIT ?3",
                    crate::store::MEMORY_ITEM_COLUMNS
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![kind, scope, limit.clamp(1, 1_000) as i64], |row| {
                        MemoryRow::from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Find a live record by its key inside a scope.
    pub async fn get_memory_record_by_key(
        &self,
        scope: &str,
        key: &str,
    ) -> Result<Option<MemoryRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let key = key.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {} FROM memory_items
                     WHERE scope = ?1 AND memory_key = ?2 AND state = 'active'
                     ORDER BY updated_at DESC LIMIT 1",
                    crate::store::MEMORY_ITEM_COLUMNS
                );
                connection
                    .query_row(&sql, params![scope, key], |row| MemoryRow::from_row(row))
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The health counters of a scope.
    ///
    /// These are the checks that tell an operator whether the memory subsystem is
    /// still whole: how many records are live, how many carry a vector, whether the
    /// full-text index still matches the records, and what was captured and when.
    pub async fn memory_health(&self, scope: &str) -> Result<MemoryHealthCounters> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let count = |sql: &str, values: Vec<SqlValue>| -> Result<i64> {
                    connection
                        .query_row(sql, params_from_iter(values.iter()), |row| {
                            row.get::<_, i64>(0)
                        })
                        .map_err(|error| PhoenixError::Storage(error.to_string()))
                };
                let text = |value: &str| SqlValue::Text(value.to_string());
                let live = count(
                    "SELECT COUNT(*) FROM memory_items WHERE scope = ?1 AND state = 'active'",
                    vec![text(&scope)],
                )?;
                let expired = count(
                    "SELECT COUNT(*) FROM memory_items WHERE scope = ?1 AND state = 'expired'",
                    vec![text(&scope)],
                )?;
                let superseded = count(
                    "SELECT COUNT(*) FROM memory_items WHERE scope = ?1 AND state = 'superseded'",
                    vec![text(&scope)],
                )?;
                let refuted = count(
                    "SELECT COUNT(*) FROM memory_items WHERE scope = ?1 AND state = 'refuted'",
                    vec![text(&scope)],
                )?;
                let embedded = count(
                    "SELECT COUNT(*) FROM memory_items WHERE scope = ?1 AND state = 'active' AND embedding IS NOT NULL",
                    vec![text(&scope)],
                )?;
                // A record that is live but has no full-text entry cannot be found by
                // keyword, which is a silent hole in the memory.
                let missing_from_index = count(
                    "SELECT COUNT(*) FROM memory_items m
                     WHERE m.scope = ?1 AND m.state = 'active'
                       AND NOT EXISTS (SELECT 1 FROM memory_fts f WHERE f.record_id = m.id)",
                    vec![text(&scope)],
                )?;
                // An index entry with no record is the other direction of the same drift.
                let orphaned_index = count(
                    "SELECT COUNT(*) FROM memory_fts f
                     WHERE NOT EXISTS (SELECT 1 FROM memory_items m WHERE m.id = f.record_id)",
                    Vec::new(),
                )?;
                let conflicts = count(
                    "SELECT COUNT(*) FROM memory_conflicts WHERE scope = ?1 AND status = 'open'",
                    vec![text(&scope)],
                )?;
                let vectors = count(
                    "SELECT COUNT(*) FROM memory_items WHERE scope = ?1 AND embedding IS NOT NULL",
                    vec![text(&scope)],
                )?;
                Ok(MemoryHealthCounters {
                    live: live.max(0) as usize,
                    expired: expired.max(0) as usize,
                    superseded: superseded.max(0) as usize,
                    refuted: refuted.max(0) as usize,
                    embedded: embedded.max(0) as usize,
                    vectors: vectors.max(0) as usize,
                    missing_from_index: missing_from_index.max(0) as usize,
                    orphaned_index: orphaned_index.max(0) as usize,
                    open_conflicts: conflicts.max(0) as usize,
                })
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The average age of the live records of each type, in days.
    pub async fn memory_age_profile(&self, scope: &str) -> Result<Vec<MemoryAge>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT kind, COUNT(*),
                                AVG(julianday('now') - julianday(created_at))
                         FROM memory_items
                         WHERE scope = ?1 AND state = 'active'
                         GROUP BY kind",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![scope], |row| {
                        Ok(MemoryAge {
                            kind: row.get(0)?,
                            count: row.get::<_, i64>(1)?.max(0) as usize,
                            average_age_days: row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// How many records each source produced, newest first.
    ///
    /// This is the capture side of the health report: it says what the agent was
    /// actually remembering, and from where.
    pub async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryCapture>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT COALESCE(source_kind, 'unknown'), kind, COUNT(*), MAX(created_at)
                         FROM memory_items
                         WHERE scope = ?1 AND state != 'deleted'
                         GROUP BY source_kind, kind
                         ORDER BY COUNT(*) DESC
                         LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![scope, limit.clamp(1, 500) as i64], |row| {
                        Ok(MemoryCapture {
                            source_kind: row.get(0)?,
                            kind: row.get(1)?,
                            count: row.get::<_, i64>(2)?.max(0) as usize,
                            last_captured_at: row.get(3)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// The counters of the memory health report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryHealthCounters {
    pub live: usize,
    pub expired: usize,
    pub superseded: usize,
    pub refuted: usize,
    /// The live records that carry a vector.
    pub embedded: usize,
    /// The records that carry a vector, live or not.
    pub vectors: usize,
    /// The live records with no full-text entry.
    pub missing_from_index: usize,
    /// The full-text entries with no record.
    pub orphaned_index: usize,
    /// The contradictions that are still open.
    pub open_conflicts: usize,
}

/// The average age of one type of record.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryAge {
    pub kind: String,
    pub count: usize,
    pub average_age_days: f64,
}

/// How many records one source produced of one type.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryCapture {
    pub source_kind: String,
    pub kind: String,
    pub count: usize,
    pub last_captured_at: Option<String>,
}

/// One proposed consolidation.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsolidationProposalRow {
    pub id: String,
    pub scope: String,
    pub plan: String,
    pub status: String,
    pub note: Option<String>,
    pub created_at: String,
    pub applied_at: Option<String>,
}

impl Store {
    // ---- consolidation proposals ---------------------------------------------

    /// Record a proposed consolidation.
    pub async fn insert_consolidation_proposal(
        &self,
        row: &ConsolidationProposalRow,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_consolidation_proposals
                             (id, scope, plan, status, note, created_at, applied_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![
                            row.id,
                            row.scope,
                            row.plan,
                            row.status,
                            row.note,
                            row.created_at,
                            row.applied_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read one proposed consolidation.
    pub async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> Result<Option<ConsolidationProposalRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT id, scope, plan, status, note, created_at, applied_at
                         FROM memory_consolidation_proposals WHERE id = ?1",
                        params![id],
                        |row| {
                            Ok(ConsolidationProposalRow {
                                id: row.get(0)?,
                                scope: row.get(1)?,
                                plan: row.get(2)?,
                                status: row.get(3)?,
                                note: row.get(4)?,
                                created_at: row.get(5)?,
                                applied_at: row.get(6)?,
                            })
                        },
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the proposed consolidations of a scope, newest first.
    pub async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ConsolidationProposalRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let status = status.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = match &status {
                    Some(_) => {
                        "SELECT id, scope, plan, status, note, created_at, applied_at
                         FROM memory_consolidation_proposals WHERE scope = ?1 AND status = ?2
                         ORDER BY created_at DESC LIMIT ?3"
                    }
                    None => {
                        "SELECT id, scope, plan, status, note, created_at, applied_at
                         FROM memory_consolidation_proposals WHERE scope = ?1
                         ORDER BY created_at DESC LIMIT ?2"
                    }
                };
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| {
                    Ok(ConsolidationProposalRow {
                        id: row.get(0)?,
                        scope: row.get(1)?,
                        plan: row.get(2)?,
                        status: row.get(3)?,
                        note: row.get(4)?,
                        created_at: row.get(5)?,
                        applied_at: row.get(6)?,
                    })
                };
                let rows = match &status {
                    Some(status) => statement
                        .query_map(params![scope, status, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    None => statement
                        .query_map(params![scope, limit.clamp(1, 500) as i64], map)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                };
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Settle a proposed consolidation.
    pub async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.to_string();
        let note = note.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_consolidation_proposals
                         SET status = ?2, note = COALESCE(?3, note), applied_at = ?4
                         WHERE id = ?1 AND status = 'pending'",
                        params![id, status, note, chrono::Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}
