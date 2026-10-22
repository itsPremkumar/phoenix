//! The epistemic layer: what the agent believes, and what it has learned.
//!
//! Two stores that answer two different questions.
//!
//! A **belief** is a proposition the agent holds, with a confidence, the evidence
//! that supports it and the evidence that contradicts it. A belief is not a fact: it
//! is the agent's current estimate, and new evidence revises it. A belief that is
//! contradicted becomes *contested* rather than silently overwritten, because
//! "the agent used to believe this and no longer does" is information the operator
//! wants to see.
//!
//! An **experience** is a situation, an action and an outcome, with the runs that
//! are the evidence for it. An experience is *gated*: it may only be applied once
//! it has enough supporting evidence, so one lucky run does not become a rule.

use phoenix_core::{PhoenixError, Result};
use rusqlite::params;
use rusqlite::OptionalExtension;

use crate::store::Store;

/// A proposition the agent holds.
#[derive(Debug, Clone, PartialEq)]
pub struct BeliefRow {
    pub id: String,
    pub scope: String,
    pub agent_id: Option<String>,
    pub proposition: String,
    pub subject: Option<String>,
    /// How sure the agent is, in `[0, 1]`.
    pub confidence: f64,
    /// `held`, `contested` or `retracted`.
    pub status: String,
    /// The records that support the belief.
    pub evidence: Vec<String>,
    /// The records that contradict it.
    pub contra_evidence: Vec<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub revised_at: Option<String>,
}

/// A situation, an action and an outcome the agent has evidence for.
#[derive(Debug, Clone, PartialEq)]
pub struct ExperienceRow {
    pub id: String,
    pub scope: String,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    /// The runs that are the evidence.
    pub evidence: Vec<String>,
    pub success_count: i64,
    pub failure_count: i64,
    /// The evidence the experience needs before it may be applied.
    pub min_evidence: i64,
    /// Whether the experience may be applied.
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_used_at: Option<String>,
}

impl ExperienceRow {
    /// Whether the experience has enough evidence to be applied.
    ///
    /// The gate is the point of the library: an experience with one success behind
    /// it is an anecdote, not a rule.
    pub fn is_usable(&self) -> bool {
        self.enabled && self.success_count >= self.min_evidence
    }
}

/// How a failed run is classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The run ran out of budget.
    Budget,
    /// The run was waiting for an approval that never came, or was refused.
    Approval,
    /// A tool failed or was denied.
    Tool,
    /// The provider failed.
    Model,
    /// The run exceeded its deadline.
    Timeout,
    /// The run was cancelled.
    Cancelled,
    /// The run failed because two of its own beliefs contradicted each other.
    Conflict,
    /// The run could not find what it needed.
    NotFound,
    /// The run failed for a reason Phoenix could not classify.
    Unknown,
}

impl FailureKind {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            FailureKind::Budget => "budget",
            FailureKind::Approval => "approval",
            FailureKind::Tool => "tool",
            FailureKind::Model => "model",
            FailureKind::Timeout => "timeout",
            FailureKind::Cancelled => "cancelled",
            FailureKind::Conflict => "conflict",
            FailureKind::NotFound => "not_found",
            FailureKind::Unknown => "unknown",
        }
    }

    /// Parse a wire name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "budget" => Some(FailureKind::Budget),
            "approval" => Some(FailureKind::Approval),
            "tool" => Some(FailureKind::Tool),
            "model" => Some(FailureKind::Model),
            "timeout" => Some(FailureKind::Timeout),
            "cancelled" => Some(FailureKind::Cancelled),
            "conflict" => Some(FailureKind::Conflict),
            "not_found" => Some(FailureKind::NotFound),
            "unknown" => Some(FailureKind::Unknown),
            _ => None,
        }
    }

    /// Every kind.
    pub const ALL: &'static [FailureKind] = &[
        FailureKind::Budget,
        FailureKind::Approval,
        FailureKind::Tool,
        FailureKind::Model,
        FailureKind::Timeout,
        FailureKind::Cancelled,
        FailureKind::Conflict,
        FailureKind::NotFound,
        FailureKind::Unknown,
    ];
}

impl Store {
    // ---- beliefs -------------------------------------------------------------

    /// Record a belief.
    pub async fn insert_belief(&self, row: &BeliefRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_beliefs
                             (id, scope, agent_id, proposition, subject, confidence, status,
                              evidence, contra_evidence, reason, created_at, updated_at, revised_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                        params![
                            row.id,
                            row.scope,
                            row.agent_id,
                            row.proposition,
                            row.subject,
                            row.confidence,
                            row.status,
                            serde_json::to_string(&row.evidence)
                                .unwrap_or_else(|_| "[]".into()),
                            serde_json::to_string(&row.contra_evidence)
                                .unwrap_or_else(|_| "[]".into()),
                            row.reason,
                            row.created_at,
                            row.updated_at,
                            row.revised_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read one belief.
    pub async fn get_belief(&self, id: &str) -> Result<Option<BeliefRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT id, scope, agent_id, proposition, subject, confidence, status,
                                evidence, contra_evidence, reason, created_at, updated_at, revised_at
                         FROM memory_beliefs WHERE id = ?1",
                        params![id],
                        belief_from_sql,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The beliefs of a scope, optionally filtered by subject.
    pub async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BeliefRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let subject = subject.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = match &subject {
                    Some(_) => {
                        "SELECT id, scope, agent_id, proposition, subject, confidence, status,
                                evidence, contra_evidence, reason, created_at, updated_at, revised_at
                         FROM memory_beliefs WHERE scope = ?1 AND subject = ?2
                         ORDER BY confidence DESC, updated_at DESC LIMIT ?3"
                    }
                    None => {
                        "SELECT id, scope, agent_id, proposition, subject, confidence, status,
                                evidence, contra_evidence, reason, created_at, updated_at, revised_at
                         FROM memory_beliefs WHERE scope = ?1
                         ORDER BY confidence DESC, updated_at DESC LIMIT ?2"
                    }
                };
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let map = |row: &rusqlite::Row<'_>| belief_from_sql(row);
                let rows = match &subject {
                    Some(subject) => statement
                        .query_map(
                            params![scope, subject, limit.clamp(1, 500) as i64],
                            map,
                        )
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

    /// Revise a belief: its confidence, its status, its evidence and the reason.
    pub async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let confidence = confidence.clamp(0.0, 1.0);
        let status = status.to_string();
        let evidence = serde_json::to_string(evidence).unwrap_or_else(|_| "[]".into());
        let contra_evidence =
            serde_json::to_string(contra_evidence).unwrap_or_else(|_| "[]".into());
        let reason = reason.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_beliefs
                         SET confidence = ?2, status = ?3, evidence = ?4, contra_evidence = ?5,
                             reason = COALESCE(?6, reason),
                             revised_at = datetime('now'),
                             updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, confidence, status, evidence, contra_evidence, reason],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- experiences ---------------------------------------------------------

    /// Record an experience.
    pub async fn insert_experience(&self, row: &ExperienceRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_experiences
                             (id, scope, situation, action, outcome, evidence, success_count,
                              failure_count, min_evidence, enabled, created_at, updated_at, last_used_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                        params![
                            row.id,
                            row.scope,
                            row.situation,
                            row.action,
                            row.outcome,
                            serde_json::to_string(&row.evidence)
                                .unwrap_or_else(|_| "[]".into()),
                            row.success_count,
                            row.failure_count,
                            row.min_evidence,
                            i64::from(row.enabled),
                            row.created_at,
                            row.updated_at,
                            row.last_used_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The experiences of a scope.
    pub async fn list_experiences(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<ExperienceRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, scope, situation, action, outcome, evidence, success_count,
                                failure_count, min_evidence, enabled, created_at, updated_at, last_used_at
                         FROM memory_experiences WHERE scope = ?1
                         ORDER BY success_count DESC, updated_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![scope, limit.clamp(1, 500) as i64],
                        experience_from_sql,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the outcome of applying an experience, so the evidence gate moves.
    pub async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let evidence = evidence.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_experiences
                         SET success_count = success_count + ?2,
                             failure_count = failure_count + ?3,
                             evidence = CASE WHEN ?4 IS NULL THEN evidence
                                            ELSE json_insert(evidence, '$[#]', ?4) END,
                             last_used_at = datetime('now'),
                             updated_at = datetime('now')
                         WHERE id = ?1",
                        params![
                            id,
                            i64::from(success),
                            i64::from(!success),
                            evidence
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Retire the experiences that no longer have the evidence to be applied.
    ///
    /// An experience that keeps failing stops being advice; it becomes a record of
    /// what not to do. The maintenance pass disables it rather than deleting it, so
    /// the history survives.
    pub async fn retire_weak_experiences(&self, scope: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE memory_experiences
                         SET enabled = 0, updated_at = datetime('now')
                         WHERE scope = ?1 AND enabled = 1
                           AND success_count < min_evidence
                           AND failure_count > success_count",
                        params![scope],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- failure classification ----------------------------------------------

    /// Classify a failed run.
    pub async fn classify_run_failure(
        &self,
        run_id: &str,
        kind: &str,
        detail: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let kind = kind.to_string();
        let detail = detail.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE runs SET failure_kind = ?2, failure_detail = ?3 WHERE id = ?1",
                        params![run_id, kind, detail],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The failed runs of a scope, grouped by their classification.
    pub async fn failure_counts(&self) -> Result<Vec<(String, usize)>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT COALESCE(failure_kind, 'unclassified'), COUNT(*)
                         FROM runs WHERE state = 'failed'
                         GROUP BY failure_kind ORDER BY COUNT(*) DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?.max(0) as usize,
                        ))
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

/// Read a belief row.
fn belief_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<BeliefRow> {
    Ok(BeliefRow {
        id: row.get(0)?,
        scope: row.get(1)?,
        agent_id: row.get(2)?,
        proposition: row.get(3)?,
        subject: row.get(4)?,
        confidence: row.get(5)?,
        status: row.get(6)?,
        evidence: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(7)?)
            .unwrap_or_default(),
        contra_evidence: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(8)?)
            .unwrap_or_default(),
        reason: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        revised_at: row.get(12)?,
    })
}

/// Read an experience row.
fn experience_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExperienceRow> {
    Ok(ExperienceRow {
        id: row.get(0)?,
        scope: row.get(1)?,
        situation: row.get(2)?,
        action: row.get(3)?,
        outcome: row.get(4)?,
        evidence: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(5)?)
            .unwrap_or_default(),
        success_count: row.get(6)?,
        failure_count: row.get(7)?,
        min_evidence: row.get(8)?,
        enabled: row.get::<_, i64>(9)? != 0,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        last_used_at: row.get(12)?,
    })
}
