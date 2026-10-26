//! Project storage: the tenant unit of work.
//!
//! A project owns a constitution, decisions, locks, handoffs, conflicts, checkpoints,
//! epistemic claims with evidence, approvals, a crew, presence, a journal and trajectories.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::store::Store;

/// A project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub constitution: String,
    pub phase: String,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

/// Operator patch for a project's mutable fields. Absent fields are unchanged; an
/// empty string clears an optional field.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ProjectPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub constitution: Option<String>,
    pub phase: Option<String>,
    pub state: Option<String>,
}

/// A recorded decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDecisionRow {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub detail: Option<String>,
    pub options: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
}

/// A held resource lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLockRow {
    pub id: String,
    pub project_id: String,
    pub resource: String,
    pub holder: String,
    pub state: String,
    pub detail: Option<String>,
    pub created_at: String,
    pub released_at: Option<String>,
}

/// A request for a lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLockRequestRow {
    pub id: String,
    pub project_id: String,
    pub resource: String,
    pub requester: String,
    pub state: String,
    pub reason: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// A handoff between agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectHandoffRow {
    pub id: String,
    pub project_id: String,
    pub from_agent: String,
    pub to_agent: String,
    pub summary: String,
    pub context: String,
    pub state: String,
    pub created_at: String,
    pub accepted_at: Option<String>,
}

/// A conflict between agents or artefacts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConflictRow {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub subject: String,
    pub detail: String,
    pub state: String,
    pub resolution: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// A restorable checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCheckpointRow {
    pub id: String,
    pub project_id: String,
    pub label: Option<String>,
    pub state: String,
    pub diff: String,
    pub created_at: String,
}

/// An epistemic claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectClaimRow {
    pub id: String,
    pub project_id: String,
    pub claim: String,
    pub detail: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// Evidence attached to a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEvidenceRow {
    pub id: String,
    pub project_id: String,
    pub claim_id: String,
    pub kind: String,
    pub detail: String,
    pub author: Option<String>,
    pub created_at: String,
}

/// An approval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectApprovalRow {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub subject: String,
    pub detail: String,
    pub state: String,
    pub decided_by: Option<String>,
    pub decision: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
}

/// A crew member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCrewRow {
    pub project_id: String,
    pub agent: String,
    pub role: Option<String>,
    pub state: String,
    pub joined_at: String,
}

/// A presence record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPresenceRow {
    pub project_id: String,
    pub agent: String,
    pub status: String,
    pub last_seen_at: String,
}

/// A journal event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEventRow {
    pub id: String,
    pub project_id: String,
    pub seq: i64,
    pub kind: String,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

/// A project goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGoalRow {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub parent_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub completed_at: Option<String>,
}

/// A recorded trajectory step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTrajectoryRow {
    pub id: String,
    pub project_id: String,
    pub goal_id: String,
    pub step: i64,
    pub state: String,
    pub created_at: String,
}

impl Store {
    /// Insert a project.
    pub async fn insert_project(&self, project: &ProjectRow) -> Result<()> {
        let pool = self.pool.clone();
        let project = project.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO projects(id, name, description, constitution, phase, state, owner_id,
                                         created_at, updated_at, archived_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        project.id,
                        project.name,
                        project.description,
                        project.constitution,
                        project.phase,
                        project.state,
                        project.owner_id,
                        project.created_at,
                        project.updated_at,
                        project.archived_at
                    ],
                )
                .map_err(|error| {
                    if is_unique_violation(&error) {
                        PhoenixError::Invalid(
                            "a project with that name already exists".into(),
                        )
                    } else {
                        PhoenixError::Storage(error.to_string())
                    }
                })?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a project.
    pub async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, description, constitution, phase, state, owner_id, created_at,
                            updated_at, archived_at
                     FROM projects WHERE id = ?1",
                    params![id],
                    |row| map_project(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a project by name.
    pub async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, description, constitution, phase, state, owner_id, created_at,
                            updated_at, archived_at
                     FROM projects WHERE name = ?1",
                    params![name],
                    |row| map_project(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List projects.
    pub async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, description, constitution, phase, state, owner_id,
                                created_at, updated_at, archived_at
                         FROM projects ORDER BY created_at ASC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![limit as i64], |row| map_project(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a project's mutable fields.
    pub async fn update_project(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        constitution: Option<&str>,
        phase: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let name = name.map(str::to_string);
        let description = description.map(str::to_string);
        let constitution = constitution.map(str::to_string);
        let phase = phase.map(str::to_string);
        let state = state.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE projects SET
                            name = COALESCE(?2, name),
                            description = COALESCE(?3, description),
                            constitution = COALESCE(?4, constitution),
                            phase = COALESCE(?5, phase),
                            state = COALESCE(?6, state),
                            updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, name, description, constitution, phase, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Archive or restore a project.
    pub async fn set_project_archived(&self, id: &str, archived: bool) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE projects SET
                            state = ?2,
                            archived_at = CASE WHEN ?2 = 'archived' THEN datetime('now') ELSE NULL END,
                            updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, if archived { "archived" } else { "active" }],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a decision.
    pub async fn insert_project_decision(&self, decision: &ProjectDecisionRow) -> Result<()> {
        let pool = self.pool.clone();
        let decision = decision.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_decisions(id, project_id, title, detail, options, state,
                                                  author, created_at, decided_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        decision.id,
                        decision.project_id,
                        decision.title,
                        decision.detail,
                        decision.options,
                        decision.state,
                        decision.author,
                        decision.created_at,
                        decision.decided_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's decisions.
    pub async fn list_project_decisions(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProjectDecisionRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, title, detail, options, state, author, created_at,
                                decided_at
                         FROM project_decisions WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectDecisionRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            title: row.get(2)?,
                            detail: row.get(3)?,
                            options: row.get(4)?,
                            state: row.get(5)?,
                            author: row.get(6)?,
                            created_at: row.get(7)?,
                            decided_at: row.get(8)?,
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

    /// Decide a recorded decision.
    pub async fn decide_project_decision(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_decisions SET state = ?2, decided_at = datetime('now')
                         WHERE id = ?1",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Take a resource lock.
    pub async fn insert_project_lock(&self, lock: &ProjectLockRow) -> Result<()> {
        let pool = self.pool.clone();
        let lock = lock.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_locks(id, project_id, resource, holder, state, detail,
                                               created_at, released_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        lock.id,
                        lock.project_id,
                        lock.resource,
                        lock.holder,
                        lock.state,
                        lock.detail,
                        lock.created_at,
                        lock.released_at
                    ],
                )
                .map_err(|error| {
                    if is_unique_violation(&error) {
                        PhoenixError::Invalid("that resource is already locked".into())
                    } else {
                        PhoenixError::Storage(error.to_string())
                    }
                })?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's locks.
    pub async fn list_project_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, resource, holder, state, detail, created_at,
                                released_at
                         FROM project_locks WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectLockRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            resource: row.get(2)?,
                            holder: row.get(3)?,
                            state: row.get(4)?,
                            detail: row.get(5)?,
                            created_at: row.get(6)?,
                            released_at: row.get(7)?,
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

    /// Release a lock.
    pub async fn release_project_lock(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_locks SET state = 'released', released_at = datetime('now')
                         WHERE id = ?1 AND state = 'held'",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Request a lock.
    pub async fn insert_project_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()> {
        let pool = self.pool.clone();
        let request = request.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_lock_requests(id, project_id, resource, requester, state,
                                                      reason, created_at, resolved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        request.id,
                        request.project_id,
                        request.resource,
                        request.requester,
                        request.state,
                        request.reason,
                        request.created_at,
                        request.resolved_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's lock requests.
    pub async fn list_project_lock_requests(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProjectLockRequestRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, resource, requester, state, reason, created_at,
                                resolved_at
                         FROM project_lock_requests WHERE project_id = ?1
                         ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectLockRequestRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            resource: row.get(2)?,
                            requester: row.get(3)?,
                            state: row.get(4)?,
                            reason: row.get(5)?,
                            created_at: row.get(6)?,
                            resolved_at: row.get(7)?,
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

    /// Resolve a lock request.
    pub async fn resolve_project_lock_request(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_lock_requests SET state = ?2, resolved_at = datetime('now')
                         WHERE id = ?1",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a handoff.
    pub async fn insert_project_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()> {
        let pool = self.pool.clone();
        let handoff = handoff.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_handoffs(id, project_id, from_agent, to_agent, summary,
                                                  context, state, created_at, accepted_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        handoff.id,
                        handoff.project_id,
                        handoff.from_agent,
                        handoff.to_agent,
                        handoff.summary,
                        handoff.context,
                        handoff.state,
                        handoff.created_at,
                        handoff.accepted_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's handoffs.
    pub async fn list_project_handoffs(&self, project_id: &str) -> Result<Vec<ProjectHandoffRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, from_agent, to_agent, summary, context, state,
                                created_at, accepted_at
                         FROM project_handoffs WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectHandoffRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            from_agent: row.get(2)?,
                            to_agent: row.get(3)?,
                            summary: row.get(4)?,
                            context: row.get(5)?,
                            state: row.get(6)?,
                            created_at: row.get(7)?,
                            accepted_at: row.get(8)?,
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

    /// Accept a handoff.
    pub async fn accept_project_handoff(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_handoffs SET state = 'accepted', accepted_at = datetime('now')
                         WHERE id = ?1 AND state = 'pending'",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a conflict.
    pub async fn insert_project_conflict(&self, conflict: &ProjectConflictRow) -> Result<()> {
        let pool = self.pool.clone();
        let conflict = conflict.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_conflicts(id, project_id, kind, subject, detail, state,
                                                  resolution, created_at, resolved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        conflict.id,
                        conflict.project_id,
                        conflict.kind,
                        conflict.subject,
                        conflict.detail,
                        conflict.state,
                        conflict.resolution,
                        conflict.created_at,
                        conflict.resolved_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's conflicts.
    pub async fn list_project_conflicts(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProjectConflictRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, kind, subject, detail, state, resolution, created_at,
                                resolved_at
                         FROM project_conflicts WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectConflictRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            kind: row.get(2)?,
                            subject: row.get(3)?,
                            detail: row.get(4)?,
                            state: row.get(5)?,
                            resolution: row.get(6)?,
                            created_at: row.get(7)?,
                            resolved_at: row.get(8)?,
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

    /// Resolve a conflict.
    pub async fn resolve_project_conflict(&self, id: &str, resolution: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let resolution = resolution.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_conflicts SET state = 'resolved', resolution = ?2,
                                                 resolved_at = datetime('now')
                         WHERE id = ?1",
                        params![id, resolution],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a checkpoint.
    pub async fn insert_project_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()> {
        let pool = self.pool.clone();
        let checkpoint = checkpoint.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_checkpoints(id, project_id, label, state, diff, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        checkpoint.id,
                        checkpoint.project_id,
                        checkpoint.label,
                        checkpoint.state,
                        checkpoint.diff,
                        checkpoint.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's checkpoints, newest first.
    pub async fn list_project_checkpoints(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProjectCheckpointRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, label, state, diff, created_at
                         FROM project_checkpoints WHERE project_id = ?1
                         ORDER BY created_at DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectCheckpointRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            label: row.get(2)?,
                            state: row.get(3)?,
                            diff: row.get(4)?,
                            created_at: row.get(5)?,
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

    /// Record an epistemic claim.
    pub async fn insert_project_claim(&self, claim: &ProjectClaimRow) -> Result<()> {
        let pool = self.pool.clone();
        let claim = claim.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_claims(id, project_id, claim, detail, state, author,
                                               created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        claim.id,
                        claim.project_id,
                        claim.claim,
                        claim.detail,
                        claim.state,
                        claim.author,
                        claim.created_at,
                        claim.updated_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's claims.
    pub async fn list_project_claims(&self, project_id: &str) -> Result<Vec<ProjectClaimRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, claim, detail, state, author, created_at, updated_at
                         FROM project_claims WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectClaimRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            claim: row.get(2)?,
                            detail: row.get(3)?,
                            state: row.get(4)?,
                            author: row.get(5)?,
                            created_at: row.get(6)?,
                            updated_at: row.get(7)?,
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

    /// Attach evidence to a claim.
    pub async fn insert_project_evidence(&self, evidence: &ProjectEvidenceRow) -> Result<()> {
        let pool = self.pool.clone();
        let evidence = evidence.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_evidence(id, project_id, claim_id, kind, detail, author,
                                                 created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        evidence.id,
                        evidence.project_id,
                        evidence.claim_id,
                        evidence.kind,
                        evidence.detail,
                        evidence.author,
                        evidence.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the evidence attached to a claim.
    pub async fn list_project_evidence(&self, claim_id: &str) -> Result<Vec<ProjectEvidenceRow>> {
        let pool = self.pool.clone();
        let claim_id = claim_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, claim_id, kind, detail, author, created_at
                         FROM project_evidence WHERE claim_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![claim_id], |row| {
                        Ok(ProjectEvidenceRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            claim_id: row.get(2)?,
                            kind: row.get(3)?,
                            detail: row.get(4)?,
                            author: row.get(5)?,
                            created_at: row.get(6)?,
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

    /// Record an approval request.
    pub async fn insert_project_approval(&self, approval: &ProjectApprovalRow) -> Result<()> {
        let pool = self.pool.clone();
        let approval = approval.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_approvals(id, project_id, kind, subject, detail, state,
                                                  decided_by, decision, created_at, decided_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        approval.id,
                        approval.project_id,
                        approval.kind,
                        approval.subject,
                        approval.detail,
                        approval.state,
                        approval.decided_by,
                        approval.decision,
                        approval.created_at,
                        approval.decided_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's approvals.
    pub async fn list_project_approvals(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProjectApprovalRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, kind, subject, detail, state, decided_by, decision,
                                created_at, decided_at
                         FROM project_approvals WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectApprovalRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            kind: row.get(2)?,
                            subject: row.get(3)?,
                            detail: row.get(4)?,
                            state: row.get(5)?,
                            decided_by: row.get(6)?,
                            decision: row.get(7)?,
                            created_at: row.get(8)?,
                            decided_at: row.get(9)?,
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

    /// Resolve an approval.
    pub async fn resolve_project_approval(
        &self,
        id: &str,
        decision: &str,
        decided_by: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let decision = decision.to_string();
        let decided_by = decided_by.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_approvals SET state = 'resolved', decision = ?2,
                                                    decided_by = ?3, decided_at = datetime('now')
                         WHERE id = ?1 AND state = 'pending'",
                        params![id, decision, decided_by],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Add a crew member.
    pub async fn add_project_crew(
        &self,
        project_id: &str,
        agent: &str,
        role: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        let agent = agent.to_string();
        let role = role.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_crew(project_id, agent, role, state)
                     VALUES (?1, ?2, ?3, 'active')
                     ON CONFLICT(project_id, agent) DO UPDATE SET
                        role = excluded.role, state = 'active'",
                    params![project_id, agent, role],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove a crew member.
    pub async fn remove_project_crew(&self, project_id: &str, agent: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        let agent = agent.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM project_crew WHERE project_id = ?1 AND agent = ?2",
                        params![project_id, agent],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's crew.
    pub async fn list_project_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT project_id, agent, role, state, joined_at
                         FROM project_crew WHERE project_id = ?1 ORDER BY agent ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectCrewRow {
                            project_id: row.get(0)?,
                            agent: row.get(1)?,
                            role: row.get(2)?,
                            state: row.get(3)?,
                            joined_at: row.get(4)?,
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

    /// Record a presence record.
    pub async fn set_project_presence(
        &self,
        project_id: &str,
        agent: &str,
        status: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        let agent = agent.to_string();
        let status = status.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_presence(project_id, agent, status, last_seen_at)
                     VALUES (?1, ?2, ?3, datetime('now'))
                     ON CONFLICT(project_id, agent) DO UPDATE SET
                        status = excluded.status, last_seen_at = datetime('now')",
                    params![project_id, agent, status],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's presence records.
    pub async fn list_project_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT project_id, agent, status, last_seen_at
                         FROM project_presence WHERE project_id = ?1 ORDER BY agent ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectPresenceRow {
                            project_id: row.get(0)?,
                            agent: row.get(1)?,
                            status: row.get(2)?,
                            last_seen_at: row.get(3)?,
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

    /// Append a journal event.
    pub async fn append_project_event(&self, event: &ProjectEventRow) -> Result<i64> {
        let pool = self.pool.clone();
        let event = event.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let seq: i64 = conn
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) + 1 FROM project_events WHERE project_id = ?1",
                        params![event.project_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                conn.execute(
                    "INSERT INTO project_events(id, project_id, seq, kind, actor, message, payload,
                                                created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        event.id,
                        event.project_id,
                        seq,
                        event.kind,
                        event.actor,
                        event.message,
                        event.payload,
                        event.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(seq)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's journal events.
    pub async fn list_project_events(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectEventRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, seq, kind, actor, message, payload, created_at
                         FROM project_events WHERE project_id = ?1 ORDER BY seq ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id, limit as i64], |row| {
                        Ok(ProjectEventRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            seq: row.get(2)?,
                            kind: row.get(3)?,
                            actor: row.get(4)?,
                            message: row.get(5)?,
                            payload: row.get(6)?,
                            created_at: row.get(7)?,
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

    /// Insert a project goal.
    pub async fn insert_project_goal(&self, goal: &ProjectGoalRow) -> Result<()> {
        let pool = self.pool.clone();
        let goal = goal.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_goals(id, project_id, title, description, state, parent_id,
                                               created_at, updated_at, completed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        goal.id,
                        goal.project_id,
                        goal.title,
                        goal.description,
                        goal.state,
                        goal.parent_id,
                        goal.created_at,
                        goal.updated_at,
                        goal.completed_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a project's goals.
    pub async fn list_project_goals(&self, project_id: &str) -> Result<Vec<ProjectGoalRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, title, description, state, parent_id, created_at,
                                updated_at, completed_at
                         FROM project_goals WHERE project_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id], |row| {
                        Ok(ProjectGoalRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            title: row.get(2)?,
                            description: row.get(3)?,
                            state: row.get(4)?,
                            parent_id: row.get(5)?,
                            created_at: row.get(6)?,
                            updated_at: row.get(7)?,
                            completed_at: row.get(8)?,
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

    /// Update a project goal's state.
    pub async fn update_project_goal_state(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE project_goals SET state = ?2, updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a trajectory step.
    pub async fn insert_project_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()> {
        let pool = self.pool.clone();
        let trajectory = trajectory.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO project_trajectories(id, project_id, goal_id, step, state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        trajectory.id,
                        trajectory.project_id,
                        trajectory.goal_id,
                        trajectory.step,
                        trajectory.state,
                        trajectory.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a goal's trajectory steps.
    pub async fn list_project_trajectories(
        &self,
        project_id: &str,
        goal_id: &str,
    ) -> Result<Vec<ProjectTrajectoryRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.to_string();
        let goal_id = goal_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, project_id, goal_id, step, state, created_at
                         FROM project_trajectories WHERE project_id = ?1 AND goal_id = ?2
                         ORDER BY step ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![project_id, goal_id], |row| {
                        Ok(ProjectTrajectoryRow {
                            id: row.get(0)?,
                            project_id: row.get(1)?,
                            goal_id: row.get(2)?,
                            step: row.get(3)?,
                            state: row.get(4)?,
                            created_at: row.get(5)?,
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

fn map_project(row: &Row<'_>) -> rusqlite::Result<ProjectRow> {
    Ok(ProjectRow {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        constitution: row.get(3)?,
        phase: row.get(4)?,
        state: row.get(5)?,
        owner_id: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        archived_at: row.get(9)?,
    })
}

fn is_unique_violation(error: &rusqlite::Error) -> bool {
    match error {
        rusqlite::Error::SqliteFailure(inner, _) => {
            inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || inner.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        }
        _ => false,
    }
}
