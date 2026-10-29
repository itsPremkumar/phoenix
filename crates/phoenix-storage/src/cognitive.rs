//! The cognitive memory tiers.
//!
//! Each tier has its own table and its own row type. Consolidation moves records between
//! tiers and journals what it moved; recall composes across tiers and journals what it found.

use phoenix_core::{PhoenixError, Result};
use rusqlite::params;

use crate::store::Store;

/// The cognitive tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Episodic,
    Semantic,
    Procedural,
    Working,
    Prospective,
}

impl Tier {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Tier::Episodic => "episodic",
            Tier::Semantic => "semantic",
            Tier::Procedural => "procedural",
            Tier::Working => "working",
            Tier::Prospective => "prospective",
        }
    }

    /// Parse a tier name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "episodic" => Some(Tier::Episodic),
            "semantic" => Some(Tier::Semantic),
            "procedural" => Some(Tier::Procedural),
            "working" => Some(Tier::Working),
            "prospective" => Some(Tier::Prospective),
            _ => None,
        }
    }

    /// Every tier.
    pub const ALL: &'static [Tier] = &[
        Tier::Episodic,
        Tier::Semantic,
        Tier::Procedural,
        Tier::Working,
        Tier::Prospective,
    ];
}

/// An episodic record: a specific event.
#[derive(Debug, Clone, PartialEq)]
pub struct EpisodicRow {
    pub id: String,
    pub scope: String,
    pub trace: String,
    pub content: String,
    pub outcome: Option<String>,
    pub strength: f64,
    pub sources: String,
    pub created_at: String,
    pub expires_at: Option<String>,
}

/// A semantic record: a distilled fact.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: Option<String>,
    pub object: Option<String>,
    pub content: String,
    pub state: String,
    pub confidence: f64,
    /// The newer semantic node that superseded this belief, if any.
    pub superseded_by: Option<String>,
    pub sources: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// Durable evidence for one semantic contradiction reconciliation decision.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticConflictRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: String,
    pub record_a: String,
    pub record_b: String,
    pub detail: String,
    /// `superseded` when the recency/confidence policy selected a winner, otherwise `contested`.
    pub outcome: String,
    pub created_at: String,
}

/// A procedural record: a learned procedure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProceduralRow {
    pub id: String,
    pub scope: String,
    pub skill_id: String,
    pub title: String,
    pub steps: String,
    pub success_count: i64,
    pub failure_count: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// A working record: short-lived task state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingRow {
    pub id: String,
    pub scope: String,
    pub task_id: String,
    pub key: String,
    pub value: String,
    pub created_at: String,
    pub expires_at: Option<String>,
}

/// A prospective record: an intention not yet carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProspectiveRow {
    pub id: String,
    pub scope: String,
    pub intent: String,
    pub state: String,
    pub trigger: String,
    pub due_at: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
}

impl Store {
    // ---- episodic ----------------------------------------------------------

    /// Insert an episode.
    pub async fn insert_episodic(&self, row: &EpisodicRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_episodic(id, scope, trace, content, outcome, strength,
                                               sources, created_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        row.id,
                        row.scope,
                        row.trace,
                        row.content,
                        row.outcome,
                        row.strength,
                        row.sources,
                        row.created_at,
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

    /// List episodes, newest first.
    pub async fn list_episodic(&self, scope: &str, limit: usize) -> Result<Vec<EpisodicRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, scope, trace, content, outcome, strength, sources, created_at,
                                expires_at
                         FROM memory_episodic WHERE scope = ?1
                         ORDER BY created_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![scope, limit as i64], |row| {
                        Ok(EpisodicRow {
                            id: row.get(0)?,
                            scope: row.get(1)?,
                            trace: row.get(2)?,
                            content: row.get(3)?,
                            outcome: row.get(4)?,
                            strength: row.get(5)?,
                            sources: row.get(6)?,
                            created_at: row.get(7)?,
                            expires_at: row.get(8)?,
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

    /// Delete an episode.
    pub async fn delete_episodic(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM memory_episodic WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- semantic ----------------------------------------------------------

    /// Insert a semantic fact.
    pub async fn insert_semantic(&self, row: &SemanticRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_semantic(id, scope, subject, predicate, object, content, state,
                                                 confidence, sources, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        row.id,
                        row.scope,
                        row.subject,
                        row.predicate,
                        row.object,
                        row.content,
                        row.state,
                        row.confidence,
                        row.sources,
                        row.created_at,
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

    /// List semantic facts.
    pub async fn list_semantic(&self, scope: &str, limit: usize) -> Result<Vec<SemanticRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, scope, subject, predicate, object, content, state, confidence,
                                sources, created_at, updated_at, superseded_by
                         FROM memory_semantic WHERE scope = ?1
                         ORDER BY created_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![scope, limit as i64], |row| {
                        Ok(SemanticRow {
                            id: row.get(0)?,
                            scope: row.get(1)?,
                            subject: row.get(2)?,
                            predicate: row.get(3)?,
                            object: row.get(4)?,
                            content: row.get(5)?,
                            state: row.get(6)?,
                            confidence: row.get(7)?,
                            sources: row.get(8)?,
                            created_at: row.get(9)?,
                            updated_at: row.get(10)?,
                            superseded_by: row.get(11)?,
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

    /// Update a semantic fact's state and confidence.
    pub async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        let confidence = confidence.map(|value| value.clamp(0.0, 1.0));
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE memory_semantic SET state = ?2,
                            confidence = COALESCE(?3, confidence),
                            updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, state, confidence],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Atomically update the states of several semantic rows in one scope.
    pub async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[SemanticConflictRow],
    ) -> Result<()> {
        if conflicts.iter().any(|conflict| {
            conflict.scope != scope
                || conflict.record_a == conflict.record_b
                || !matches!(conflict.outcome.as_str(), "superseded" | "contested")
        }) {
            return Err(PhoenixError::Invalid("semantic conflict evidence is invalid".into()));
        }
        if updates.is_empty() && conflicts.is_empty() {
            return Ok(());
        }
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let updates = updates.to_vec();
        let conflicts = conflicts.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                for (id, expected_state, state, superseded_by) in updates {
                    let changed = tx
                        .execute(
                            "UPDATE memory_semantic SET state = ?4, superseded_by = ?5, updated_at = datetime('now') WHERE scope = ?1 AND id = ?2 AND state = ?3",
                            params![scope, id, expected_state, state, superseded_by],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if changed != 1 {
                        return Err(PhoenixError::Storage(format!(
                            "semantic row `{id}` changed or disappeared during reconciliation"
                        )));
                    }
                }
                for conflict in conflicts {
                    tx.execute(
                        "INSERT OR IGNORE INTO memory_semantic_conflicts
                             (id, scope, subject, predicate, record_a, record_b, detail, outcome, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![conflict.id, scope, conflict.subject, conflict.predicate,
                            conflict.record_a, conflict.record_b, conflict.detail,
                            conflict.outcome, conflict.created_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read durable semantic reconciliation evidence for one scope.
    pub async fn list_semantic_conflicts(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<SemanticConflictRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT id, scope, subject, predicate, record_a, record_b, detail, outcome, created_at
                     FROM memory_semantic_conflicts WHERE scope = ?1 ORDER BY created_at DESC LIMIT ?2",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt.query_map(params![scope, limit.clamp(1, 500) as i64], |row| {
                    Ok(SemanticConflictRow {
                        id: row.get(0)?, scope: row.get(1)?, subject: row.get(2)?,
                        predicate: row.get(3)?, record_a: row.get(4)?, record_b: row.get(5)?,
                        detail: row.get(6)?, outcome: row.get(7)?, created_at: row.get(8)?,
                    })
                }).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        }).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a semantic fact.
    pub async fn delete_semantic(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM memory_semantic WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- procedural --------------------------------------------------------

    /// Insert a procedure, replacing any procedure for the same skill.
    pub async fn insert_procedural(&self, row: &ProceduralRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_procedural(id, scope, skill_id, title, steps, success_count,
                                                   failure_count, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(scope, skill_id) DO UPDATE SET
                        title = excluded.title, steps = excluded.steps,
                        updated_at = datetime('now')",
                    params![
                        row.id,
                        row.scope,
                        row.skill_id,
                        row.title,
                        row.steps,
                        row.success_count,
                        row.failure_count,
                        row.created_at,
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

    /// List procedures.
    pub async fn list_procedural(&self, scope: &str) -> Result<Vec<ProceduralRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, scope, skill_id, title, steps, success_count, failure_count,
                                created_at, updated_at
                         FROM memory_procedural WHERE scope = ?1 ORDER BY skill_id ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![scope], |row| {
                        Ok(ProceduralRow {
                            id: row.get(0)?,
                            scope: row.get(1)?,
                            skill_id: row.get(2)?,
                            title: row.get(3)?,
                            steps: row.get(4)?,
                            success_count: row.get(5)?,
                            failure_count: row.get(6)?,
                            created_at: row.get(7)?,
                            updated_at: row.get(8)?,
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

    /// Delete a procedure.
    pub async fn delete_procedural(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM memory_procedural WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- working -----------------------------------------------------------

    /// Set a working-memory entry.
    pub async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let scope = scope.to_string();
        let task_id = task_id.to_string();
        let key = key.to_string();
        let value = value.to_string();
        let expires_at = expires_at.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_working(id, scope, task_id, key, value, created_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'), ?6)
                     ON CONFLICT(scope, task_id, key) DO UPDATE SET
                        value = excluded.value, expires_at = excluded.expires_at",
                    params![id, scope, task_id, key, value, expires_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List working-memory entries.
    pub async fn list_working(&self, scope: &str) -> Result<Vec<WorkingRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, scope, task_id, key, value, created_at, expires_at
                         FROM memory_working WHERE scope = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![scope], |row| {
                        Ok(WorkingRow {
                            id: row.get(0)?,
                            scope: row.get(1)?,
                            task_id: row.get(2)?,
                            key: row.get(3)?,
                            value: row.get(4)?,
                            created_at: row.get(5)?,
                            expires_at: row.get(6)?,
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

    /// Clear the working memory for a scope.
    pub async fn clear_working(&self, scope: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM memory_working WHERE scope = ?1",
                        params![scope],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove one working-memory entry without affecting other task state.
    pub async fn delete_working(&self, scope: &str, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM memory_working WHERE scope = ?1 AND id = ?2",
                        params![scope, id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- prospective -------------------------------------------------------

    /// Insert an intention.
    pub async fn insert_prospective(&self, row: &ProspectiveRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_prospective(id, scope, intent, state, trigger, due_at,
                                                  created_at, completed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        row.id,
                        row.scope,
                        row.intent,
                        row.state,
                        row.trigger,
                        row.due_at,
                        row.created_at,
                        row.completed_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List intentions.
    pub async fn list_prospective(&self, scope: &str) -> Result<Vec<ProspectiveRow>> {
        let pool = self.pool.clone();
        let scope = scope.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, scope, intent, state, trigger, due_at, created_at, completed_at
                         FROM memory_prospective WHERE scope = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![scope], |row| {
                        Ok(ProspectiveRow {
                            id: row.get(0)?,
                            scope: row.get(1)?,
                            intent: row.get(2)?,
                            state: row.get(3)?,
                            trigger: row.get(4)?,
                            due_at: row.get(5)?,
                            created_at: row.get(6)?,
                            completed_at: row.get(7)?,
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

    /// Move an intention to a terminal state.
    pub async fn resolve_prospective(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE memory_prospective SET state = ?2, completed_at = datetime('now')
                         WHERE id = ?1 AND state = 'pending'",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- consolidation and recall -----------------------------------------

    /// Move the strongest episodes into semantic facts.
    ///
    /// The fact is the episode's content, its state is `asserted`, and its confidence is the
    /// episode's strength. The consolidation is journalled.
    pub async fn consolidate(&self, scope: &str, threshold: f64) -> Result<(usize, Vec<String>)> {
        let episodes = self.list_episodic(scope, 500).await?;
        let mut moved = 0usize;
        let mut created = Vec::new();
        for episode in episodes {
            if episode.strength < threshold {
                continue;
            }
            let id = format!("msem_{}", phoenix_core::MemoryId::new().simple());
            let fact = SemanticRow {
                id: id.clone(),
                scope: scope.to_string(),
                subject: "episode".into(),
                predicate: None,
                object: None,
                content: episode.content.clone(),
                state: "asserted".into(),
                confidence: episode.strength,
                superseded_by: None,
                sources: episode.sources.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
            };
            self.insert_semantic(&fact).await?;
            created.push(id);
            moved += 1;
        }
        if moved > 0 {
            self.journal_consolidation(scope, "episodic", "semantic", moved, &created)
                .await?;
        }
        Ok((moved, created))
    }

    /// Record what a consolidation moved.
    pub async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = format!("mcon_{}", phoenix_core::MemoryId::new().simple());
        let scope = scope.to_string();
        let from_tier = from_tier.to_string();
        let to_tier = to_tier.to_string();
        let moved = moved as i64;
        let detail = serde_json::to_string(identifiers).unwrap_or_else(|_| "[]".into());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_consolidation_log(id, scope, from_tier, to_tier, moved, detail,
                                                        created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'))",
                    params![id, scope, from_tier, to_tier, moved, detail],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record what a recall found.
    pub async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = format!("mrec_{}", phoenix_core::MemoryId::new().simple());
        let scope = scope.to_string();
        let query = query.to_string();
        let tiers = serde_json::to_string(tiers).unwrap_or_else(|_| "[]".into());
        let hits = serde_json::to_string(hits).unwrap_or_else(|_| "[]".into());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO memory_recall_log(id, scope, query, tiers, hits, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
                    params![id, scope, query, tiers, hits],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The count of records in each tier.
    pub async fn cognitive_overview(&self, scope: &str) -> Result<Vec<(String, usize)>> {
        let mut overview = Vec::new();
        overview.push((
            "episodic".into(),
            self.list_episodic(scope, 1000).await?.len(),
        ));
        overview.push((
            "semantic".into(),
            self.list_semantic(scope, 1000).await?.len(),
        ));
        overview.push((
            "procedural".into(),
            self.list_procedural(scope).await?.len(),
        ));
        overview.push(("working".into(), self.list_working(scope).await?.len()));
        overview.push((
            "prospective".into(),
            self.list_prospective(scope).await?.len(),
        ));
        Ok(overview)
    }
}
