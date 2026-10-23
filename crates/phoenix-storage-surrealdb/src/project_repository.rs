//! The project repository over SurrealDB.
//!
//! A project and its satellites — decisions, locks and lock requests, handoffs,
//! conflicts, checkpoints, crew, presence, the journal and goal trajectories —
//! all reference the project record with ON DELETE CASCADE, so the collaboration
//! history of a project lives and dies with it.

use async_trait::async_trait;
use phoenix_core::{EventId, PhoenixError, Result};
use phoenix_storage::{
    ProjectCheckpointRow, ProjectConflictRow, ProjectCrewRow, ProjectDecisionRow, ProjectEventRow,
    ProjectHandoffRow, ProjectLockRequestRow, ProjectLockRow, ProjectPatch, ProjectPresenceRow,
    ProjectRepository, ProjectRow, ProjectTrajectoryRow,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::{engine::value, SurrealEngine, SurrealError, SurrealResult};

const LEGACY_OWNER: &str = "__legacy__";
const MAX_LIST_LIMIT: i64 = 500;

fn storage(error: impl std::fmt::Display) -> PhoenixError {
    PhoenixError::Storage(error.to_string())
}

fn parse_datetime(raw: &str, field: &str) -> SurrealResult<Datetime> {
    raw.parse::<Datetime>().map_err(|error| {
        SurrealError::Record(format!("invalid RFC3339 {field} datetime: {error}"))
    })
}

fn optional_datetime(raw: Option<&str>, field: &str) -> SurrealResult<Option<Datetime>> {
    match raw {
        Some(raw) => parse_datetime(raw, field).map(Some),
        None => Ok(None),
    }
}

fn record_key(id: &RecordId) -> String {
    match &id.key {
        RecordIdKey::String(value) => value.clone(),
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn project_row(record: crate::ProjectRecord) -> ProjectRow {
    ProjectRow {
        id: record.record_id,
        name: record.name,
        description: record.description,
        constitution: record.constitution,
        phase: record.phase,
        state: record.state,
        owner_id: Some(record.owner_id),
        created_at: record.created_at.to_string(),
        updated_at: record.updated_at.map(|time| time.to_string()),
        archived_at: record.archived_at.map(|time| time.to_string()),
    }
}

fn project_record(row: &ProjectRow, owner_id: &str) -> SurrealResult<crate::ProjectRecord> {
    Ok(crate::ProjectRecord {
        id: RecordId::new("project", row.id.as_str()),
        record_id: row.id.clone(),
        owner_id: row
            .owner_id
            .clone()
            .unwrap_or_else(|| owner_id.to_string()),
        name: row.name.clone(),
        description: row.description.clone(),
        constitution: row.constitution.clone(),
        phase: row.phase.clone(),
        state: row.state.clone(),
        created_at: parse_datetime(&row.created_at, "created_at")?,
        updated_at: optional_datetime(row.updated_at.as_deref(), "updated_at")?,
        archived_at: optional_datetime(row.archived_at.as_deref(), "archived_at")?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct DecisionRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    title: String,
    detail: Option<String>,
    options: String,
    state: String,
    author: Option<String>,
    created_at: Datetime,
    decided_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct LockRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    resource: String,
    holder: String,
    state: String,
    detail: Option<String>,
    created_at: Datetime,
    released_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct LockRequestRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    resource: String,
    requester: String,
    state: String,
    reason: Option<String>,
    created_at: Datetime,
    resolved_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct HandoffRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    from_agent: String,
    to_agent: String,
    summary: String,
    context: String,
    state: String,
    created_at: Datetime,
    accepted_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ConflictRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    kind: String,
    subject: String,
    detail: String,
    state: String,
    resolution: Option<String>,
    created_at: Datetime,
    resolved_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CheckpointRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    label: Option<String>,
    state: String,
    diff: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CrewRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    agent: String,
    role: Option<String>,
    state: String,
    joined_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct PresenceRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    agent: String,
    status: String,
    last_seen_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct JournalRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    seq: i64,
    kind: String,
    actor: Option<String>,
    message: Option<String>,
    payload: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct TrajectoryRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: RecordId,
    goal_id: String,
    step: i64,
    state: String,
    created_at: Datetime,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct MaxSeq {
    seq: i64,
}

/// The SurrealDB project repository, bound to one owner.
#[derive(Clone)]
pub struct SurrealProjectRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealProjectRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn project_id(id: &str) -> RecordId {
        RecordId::new("project", id)
    }

    async fn write<T>(&self, id: RecordId, record: T) -> SurrealResult<()>
    where
        T: SurrealValue,
    {
        self.engine
            .db()
            .upsert::<Option<T>>(id)
            .content(record)
            .await
            .map_err(|error| SurrealError::Record(format!("cannot write project record: {error}")))?;
        Ok(())
    }

    async fn ensure_project(&self, id: &str) -> Result<()> {
        let projects: Vec<crate::ProjectRecord> = self
            .engine
            .query_with("SELECT * FROM $id;", vec![("id", value(Self::project_id(id)))])
            .await
            .map_err(storage)?;
        match projects.first() {
            Some(project) if project.owner_id == LEGACY_OWNER || project.owner_id == self.owner_id => {
                Ok(())
            }
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "project",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl ProjectRepository for SurrealProjectRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        let existing: Vec<crate::ProjectRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project WHERE name = $name AND (owner_id = $owner OR owner_id = $legacy) LIMIT 1;",
                vec![
                    ("name", value(project.name.clone())),
                    ("owner", value(self.owner_id.clone())),
                    ("legacy", value(LEGACY_OWNER.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        if existing.first().is_some() {
            return Err(PhoenixError::Invalid(format!(
                "project name `{}` already exists",
                project.name
            )));
        }
        let record = project_record(project, &self.owner_id).map_err(storage)?;
        let id = record.id.clone();
        self.engine
            .db()
            .upsert::<Option<crate::ProjectRecord>>(id)
            .content(record)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot write project: {error}"))
            })
            .map_err(storage)?;
        Ok(())
    }

    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        let projects: Vec<crate::ProjectRecord> = self
            .engine
            .query_with("SELECT * FROM $id;", vec![("id", value(Self::project_id(id)))])
            .await
            .map_err(storage)?;
        Ok(projects
            .into_iter()
            .next()
            .filter(|record| record.owner_id == LEGACY_OWNER || record.owner_id == self.owner_id)
            .map(project_row))
    }

    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        let projects: Vec<crate::ProjectRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project WHERE name = $name ORDER BY id LIMIT 1;",
                vec![("name", value(name.to_string()))],
            )
            .await
            .map_err(storage)?;
        Ok(projects
            .into_iter()
            .next()
            .filter(|record| record.owner_id == LEGACY_OWNER || record.owner_id == self.owner_id)
            .map(project_row))
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let projects: Vec<crate::ProjectRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project WHERE owner_id = $owner OR owner_id = $legacy \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("legacy", value(LEGACY_OWNER.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(projects.into_iter().map(project_row).collect())
    }

    async fn update_project(&self, id: &str, patch: &ProjectPatch) -> Result<()> {
        self.ensure_project(id).await?;
        let name = patch.name.clone().filter(|value| !value.trim().is_empty());
        let description = patch.description.clone().filter(|value| !value.trim().is_empty());
        let constitution = patch
            .constitution
            .clone()
            .filter(|value| !value.trim().is_empty());
        let phase = patch.phase.clone().filter(|value| !value.trim().is_empty());
        let state = patch.state.clone().filter(|value| !value.trim().is_empty());
        let changed = self
            .engine
            .query_with::<crate::ProjectRecord>(
                "UPDATE $id SET \
                    name = IF $name != NONE THEN $name ELSE name END, \
                    description = IF $description != NONE THEN $description ELSE description END, \
                    constitution = IF $constitution != NONE THEN $constitution ELSE constitution END, \
                    phase = IF $phase != NONE THEN $phase ELSE phase END, \
                    state = IF $state != NONE THEN $state ELSE state END, \
                    updated_at = time::now() RETURN AFTER;",
                vec![
                    ("id", value(Self::project_id(id))),
                    ("name", value(name)),
                    ("description", value(description)),
                    ("constitution", value(constitution)),
                    ("phase", value(phase)),
                    ("state", value(state)),
                ],
            )
            .await
            .map_err(storage)?;
        if changed.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "project",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()> {
        self.ensure_project(&decision.project_id).await?;
        let record = DecisionRecord {
            id: RecordId::new("project_decision", decision.id.as_str()),
            record_id: decision.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&decision.project_id),
            title: decision.title.clone(),
            detail: decision.detail.clone(),
            options: decision.options.clone(),
            state: decision.state.clone(),
            author: decision.author.clone(),
            created_at: parse_datetime(&decision.created_at, "created_at").map_err(storage)?,
            decided_at: optional_datetime(decision.decided_at.as_deref(), "decided_at")
                .map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_decisions(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectDecisionRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<DecisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_decision WHERE project_id = $project \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectDecisionRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                title: record.title,
                detail: record.detail,
                options: record.options,
                state: record.state,
                author: record.author,
                created_at: record.created_at.to_string(),
                decided_at: record.decided_at.map(|time| time.to_string()),
            })
            .collect())
    }

    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()> {
        self.ensure_project(&lock.project_id).await?;
        let record = LockRecord {
            id: RecordId::new("project_lock", lock.id.as_str()),
            record_id: lock.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&lock.project_id),
            resource: lock.resource.clone(),
            holder: lock.holder.clone(),
            state: lock.state.clone(),
            detail: lock.detail.clone(),
            created_at: parse_datetime(&lock.created_at, "created_at").map_err(storage)?,
            released_at: optional_datetime(lock.released_at.as_deref(), "released_at")
                .map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>> {
        let records: Vec<LockRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_lock WHERE project_id = $project AND resource = $resource \
                 AND state = 'held' ORDER BY created_at DESC LIMIT 1;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("resource", value(resource.to_string())),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records.into_iter().next().map(|record| ProjectLockRow {
            id: record.record_id,
            project_id: project_id.to_string(),
            resource: record.resource,
            holder: record.holder,
            state: record.state,
            detail: record.detail,
            created_at: record.created_at.to_string(),
            released_at: record.released_at.map(|time| time.to_string()),
        }))
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>> {
        let records: Vec<LockRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_lock WHERE project_id = $project ORDER BY created_at ASC;",
                vec![("project", value(Self::project_id(project_id)))],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectLockRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                resource: record.resource,
                holder: record.holder,
                state: record.state,
                detail: record.detail,
                created_at: record.created_at.to_string(),
                released_at: record.released_at.map(|time| time.to_string()),
            })
            .collect())
    }

    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()> {
        self.ensure_project(&request.project_id).await?;
        let record = LockRequestRecord {
            id: RecordId::new("project_lock_request", request.id.as_str()),
            record_id: request.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&request.project_id),
            resource: request.resource.clone(),
            requester: request.requester.clone(),
            state: request.state.clone(),
            reason: request.reason.clone(),
            created_at: parse_datetime(&request.created_at, "created_at").map_err(storage)?,
            resolved_at: optional_datetime(request.resolved_at.as_deref(), "resolved_at")
                .map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>> {
        let records: Vec<LockRequestRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_lock_request WHERE project_id = $project \
                 ORDER BY created_at ASC;",
                vec![("project", value(Self::project_id(project_id)))],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectLockRequestRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                resource: record.resource,
                requester: record.requester,
                state: record.state,
                reason: record.reason,
                created_at: record.created_at.to_string(),
                resolved_at: record.resolved_at.map(|time| time.to_string()),
            })
            .collect())
    }

    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()> {
        self.ensure_project(&handoff.project_id).await?;
        let record = HandoffRecord {
            id: RecordId::new("project_handoff", handoff.id.as_str()),
            record_id: handoff.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&handoff.project_id),
            from_agent: handoff.from_agent.clone(),
            to_agent: handoff.to_agent.clone(),
            summary: handoff.summary.clone(),
            context: handoff.context.clone(),
            state: handoff.state.clone(),
            created_at: parse_datetime(&handoff.created_at, "created_at").map_err(storage)?,
            accepted_at: optional_datetime(handoff.accepted_at.as_deref(), "accepted_at")
                .map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_handoffs(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectHandoffRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<HandoffRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_handoff WHERE project_id = $project \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectHandoffRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                from_agent: record.from_agent,
                to_agent: record.to_agent,
                summary: record.summary,
                context: record.context,
                state: record.state,
                created_at: record.created_at.to_string(),
                accepted_at: record.accepted_at.map(|time| time.to_string()),
            })
            .collect())
    }

    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()> {
        self.ensure_project(&conflict.project_id).await?;
        let record = ConflictRecord {
            id: RecordId::new("project_conflict", conflict.id.as_str()),
            record_id: conflict.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&conflict.project_id),
            kind: conflict.kind.clone(),
            subject: conflict.subject.clone(),
            detail: conflict.detail.clone(),
            state: conflict.state.clone(),
            resolution: conflict.resolution.clone(),
            created_at: parse_datetime(&conflict.created_at, "created_at").map_err(storage)?,
            resolved_at: optional_datetime(conflict.resolved_at.as_deref(), "resolved_at")
                .map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_conflicts(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectConflictRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<ConflictRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_conflict WHERE project_id = $project \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectConflictRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                kind: record.kind,
                subject: record.subject,
                detail: record.detail,
                state: record.state,
                resolution: record.resolution,
                created_at: record.created_at.to_string(),
                resolved_at: record.resolved_at.map(|time| time.to_string()),
            })
            .collect())
    }

    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()> {
        self.ensure_project(&checkpoint.project_id).await?;
        let record = CheckpointRecord {
            id: RecordId::new("project_checkpoint", checkpoint.id.as_str()),
            record_id: checkpoint.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&checkpoint.project_id),
            label: checkpoint.label.clone(),
            state: checkpoint.state.clone(),
            diff: checkpoint.diff.clone(),
            created_at: parse_datetime(&checkpoint.created_at, "created_at").map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_checkpoints(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectCheckpointRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<CheckpointRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_checkpoint WHERE project_id = $project \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectCheckpointRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                label: record.label,
                state: record.state,
                diff: record.diff,
                created_at: record.created_at.to_string(),
            })
            .collect())
    }

    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()> {
        self.ensure_project(&crew.project_id).await?;
        let record = CrewRecord {
            id: RecordId::new(
                "project_crew",
                format!("{}_{}", crew.project_id, crew.agent).as_str(),
            ),
            record_id: format!("{}_{}", crew.project_id, crew.agent),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&crew.project_id),
            agent: crew.agent.clone(),
            role: crew.role.clone(),
            state: crew.state.clone(),
            joined_at: Datetime::now(),
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>> {
        let records: Vec<CrewRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_crew WHERE project_id = $project ORDER BY joined_at ASC;",
                vec![("project", value(Self::project_id(project_id)))],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectCrewRow {
                project_id: project_id.to_string(),
                agent: record.agent,
                role: record.role,
                state: record.state,
                joined_at: record.joined_at.to_string(),
            })
            .collect())
    }

    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()> {
        self.ensure_project(&presence.project_id).await?;
        let seen_at = parse_datetime(&presence.last_seen_at, "last_seen_at").map_err(storage)?;
        let record = PresenceRecord {
            id: RecordId::new(
                "project_presence",
                format!("{}_{}", presence.project_id, presence.agent).as_str(),
            ),
            record_id: format!("{}_{}", presence.project_id, presence.agent),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&presence.project_id),
            agent: presence.agent.clone(),
            status: presence.status.clone(),
            last_seen_at: seen_at,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>> {
        let records: Vec<PresenceRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_presence WHERE project_id = $project \
                 ORDER BY last_seen_at DESC;",
                vec![("project", value(Self::project_id(project_id)))],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectPresenceRow {
                project_id: project_id.to_string(),
                agent: record.agent,
                status: record.status,
                last_seen_at: record.last_seen_at.to_string(),
            })
            .collect())
    }

    async fn append_journal(&self, entry: &ProjectEventRow) -> Result<()> {
        self.ensure_project(&entry.project_id).await?;
        let seq = {
            let rows: Vec<MaxSeq> = self
                .engine
                .query_with(
                    "SELECT math::max(seq) AS seq FROM project_event WHERE project_id = $project;",
                    vec![("project", value(Self::project_id(&entry.project_id)))],
                )
                .await
                .map_err(storage)?;
            rows.first().map(|row| row.seq).unwrap_or(0) + 1
        };
        let record = JournalRecord {
            id: RecordId::new("project_event", EventId::new().to_string().as_str()),
            record_id: EventId::new().to_string(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&entry.project_id),
            seq,
            kind: entry.kind.clone(),
            actor: entry.actor.clone(),
            message: entry.message.clone(),
            payload: entry.payload.clone(),
            created_at: parse_datetime(&entry.created_at, "created_at").map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_journal(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectEventRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<JournalRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_event WHERE project_id = $project \
                 ORDER BY seq DESC LIMIT $limit;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectEventRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                seq: record.seq,
                kind: record.kind,
                actor: record.actor,
                message: record.message,
                payload: record.payload,
                created_at: record.created_at.to_string(),
            })
            .collect())
    }

    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()> {
        self.ensure_project(&trajectory.project_id).await?;
        let record = TrajectoryRecord {
            id: RecordId::new("project_trajectory", trajectory.id.as_str()),
            record_id: trajectory.id.clone(),
            owner_id: self.owner_id.clone(),
            project_id: Self::project_id(&trajectory.project_id),
            goal_id: trajectory.goal_id.clone(),
            step: trajectory.step,
            state: trajectory.state.clone(),
            created_at: parse_datetime(&trajectory.created_at, "created_at").map_err(storage)?,
        };
        self.write(record.id.clone(), record).await.map_err(storage)
    }

    async fn list_trajectories(
        &self,
        project_id: &str,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectTrajectoryRow>> {
        let limit = limit.clamp(1, MAX_LIST_LIMIT as usize) as i64;
        let records: Vec<TrajectoryRecord> = self
            .engine
            .query_with(
                "SELECT * FROM project_trajectory WHERE project_id = $project AND goal_id = $goal \
                 ORDER BY step ASC LIMIT $limit;",
                vec![
                    ("project", value(Self::project_id(project_id))),
                    ("goal", value(goal_id.to_string())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(storage)?;
        Ok(records
            .into_iter()
            .map(|record| ProjectTrajectoryRow {
                id: record.record_id,
                project_id: project_id.to_string(),
                goal_id: record.goal_id,
                step: record.step,
                state: record.state,
                created_at: record.created_at.to_string(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn project_satellites_round_trip() {
        let repository = SurrealProjectRepository::new(
            SurrealEngine::open_in_memory().await.expect("engine opens"),
            "owner-a",
        );

        let project = ProjectRow {
            id: "proj_1".into(),
            name: "Apollo".into(),
            description: Some("Land on the moon".into()),
            constitution: "test honestly".into(),
            phase: "discovery".into(),
            state: "active".into(),
            owner_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        };
        repository
            .create_project(&project)
            .await
            .expect("project is created");

        let fetched = repository
            .get_project("proj_1")
            .await
            .expect("project is readable")
            .expect("project exists");
        assert_eq!(fetched.name, "Apollo");

        repository
            .update_project(
                "proj_1",
                &ProjectPatch {
                    phase: Some("execution".into()),
                    ..Default::default()
                },
            )
            .await
            .expect("project is patched");
        let patched = repository
            .get_project("proj_1")
            .await
            .expect("patched project is readable")
            .expect("project exists");
        assert_eq!(patched.phase, "execution");

        repository
            .create_decision(&ProjectDecisionRow {
                id: "dec_1".into(),
                project_id: "proj_1".into(),
                title: "Use hypergolic fuels".into(),
                detail: None,
                options: "[]".into(),
                state: "open".into(),
                author: Some("wernher".into()),
                created_at: "2026-01-02T00:00:00Z".into(),
                decided_at: None,
            })
            .await
            .expect("decision is created");
        let decisions = repository
            .list_decisions("proj_1", 10)
            .await
            .expect("decisions are readable");
        assert_eq!(decisions.len(), 1);

        repository
            .create_lock(&ProjectLockRow {
                id: "lock_1".into(),
                project_id: "proj_1".into(),
                resource: "docs/architecture.md".into(),
                holder: "agent-a".into(),
                state: "held".into(),
                detail: None,
                created_at: "2026-01-02T00:00:00Z".into(),
                released_at: None,
            })
            .await
            .expect("lock is created");
        assert!(
            repository
                .get_lock("proj_1", "docs/architecture.md")
                .await
                .expect("lock is readable")
                .is_some()
        );

        repository
            .add_crew_member(&ProjectCrewRow {
                project_id: "proj_1".into(),
                agent: "agent-a".into(),
                role: Some("architect".into()),
                state: "active".into(),
                joined_at: "2026-01-02T00:00:00Z".into(),
            })
            .await
            .expect("crew member is added");
        let crew = repository
            .list_crew("proj_1")
            .await
            .expect("crew is readable");
        assert_eq!(crew.len(), 1);

        repository
            .append_journal(&ProjectEventRow {
                id: String::new(),
                project_id: "proj_1".into(),
                seq: 0,
                kind: "project.created".into(),
                actor: Some("owner-a".into()),
                message: Some("project opened".into()),
                payload: "{}".into(),
                created_at: "2026-01-02T00:00:00Z".into(),
            })
            .await
            .expect("journal entry is appended");
        let journal = repository
            .list_journal("proj_1", 10)
            .await
            .expect("journal is readable");
        assert_eq!(journal.len(), 1);
        assert_eq!(journal[0].seq, 1);
    }
}
