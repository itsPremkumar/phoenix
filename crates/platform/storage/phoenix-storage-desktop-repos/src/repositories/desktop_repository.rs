//! `SurrealDB` implementation of the desktop embodiment record repository.
//!
//! Every row is owner scoped: reads and writes always filter on `owner_id`,
//! and a session id is resolved through the owner before child rows are
//! appended. Observations store metadata plus an `artifact_ref` pointer only.

use crate::desktop::{
    DesktopActionRow, DesktopAnnotationRow, DesktopApprovalRow, DesktopObservationRow,
    DesktopSessionRow, APPROVAL_DECISIONS, APPROVAL_EXPIRED, APPROVAL_PENDING, PLATFORMS,
    SESSION_STATUSES, SESSION_STATUS_ACTIVE, SESSION_STATUS_EDITING, SESSION_STATUS_IDLE,
    SESSION_STATUS_PAUSED, SESSION_STATUS_REVIEWING, SESSION_STATUS_TERMINATED,
};
use crate::engine::{optional, value, SurrealEngine};
use crate::repositories::common::record_key_from_id;
use crate::DesktopRepository;
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use surrealdb::types::{Datetime, RecordId, SurrealValue};
use uuid::Uuid;

const SESSION_TABLE: &str = "desktop_session";

/// Bounds mirror the schema assertions so a bad value fails with a typed
/// error before the store is touched. Byte length is checked in Rust and
/// character length in the schema: bytes >= characters, so a value accepted
/// here always satisfies the DDL assert.
const MAX_ID: usize = 128;
const MAX_BACKEND: usize = 64;
const MAX_WINDOW: usize = 512;
const MAX_ARTIFACT_REF: usize = 1024;
const MAX_OUTCOME: usize = 64;
const MAX_SUMMARY: usize = 4096;
const MAX_PRINCIPAL: usize = 256;
/// One page is bounded so a caller cannot request an unbounded scan.
const MAX_LIST_LIMIT: usize = 500;
/// Principal recorded when a lifecycle change invalidates a pending approval.
const SYSTEM_PRINCIPAL: &str = "system";

#[derive(Debug, Clone, SurrealValue)]
struct SessionRecord {
    record_id: String,
    owner_id: String,
    platform: String,
    backend: String,
    started_at: Datetime,
    ended_at: Option<Datetime>,
    status: String,
    model_roles: surrealdb::types::Value,
}

#[derive(Debug, Clone, SurrealValue)]
struct ObservationRecord {
    record_id: String,
    owner_id: String,
    session: RecordId,
    observation_id: i64,
    bounds: surrealdb::types::Value,
    monitors: surrealdb::types::Value,
    window: Option<String>,
    artifact_ref: Option<String>,
    at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct ActionRecord {
    record_id: String,
    owner_id: String,
    session: RecordId,
    observation_id: i64,
    action: surrealdb::types::Value,
    target: Option<surrealdb::types::Value>,
    outcome: String,
    latency_ms: Option<i64>,
    at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct ApprovalRecord {
    record_id: String,
    owner_id: String,
    session: RecordId,
    review_id: i64,
    summary: String,
    decision: String,
    principal: String,
    at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct AnnotationRecord {
    record_id: String,
    owner_id: String,
    session: RecordId,
    shapes: surrealdb::types::Value,
    at: Datetime,
}

/// Desktop records in the external `SurrealDB` store, scoped to one owner.
#[derive(Clone)]
pub struct SurrealDesktopRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl std::fmt::Debug for SurrealDesktopRepository {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SurrealDesktopRepository")
            .field("owner_id", &self.owner_id)
            .finish_non_exhaustive()
    }
}

impl SurrealDesktopRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn link(session_id: &str) -> RecordId {
        RecordId::new(SESSION_TABLE, session_id)
    }

    fn session_row(record: SessionRecord) -> DesktopSessionRow {
        DesktopSessionRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            platform: record.platform,
            backend: record.backend,
            started_at: record.started_at.to_string(),
            ended_at: record.ended_at.map(|at| at.to_string()),
            status: record.status,
            model_roles: record.model_roles.into_json_value(),
        }
    }

    fn observation_row(record: ObservationRecord) -> DesktopObservationRow {
        DesktopObservationRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            session_id: record_key_from_id(&record.session),
            observation_id: record.observation_id,
            bounds: record.bounds.into_json_value(),
            monitors: record.monitors.into_json_value(),
            window: record.window,
            artifact_ref: record.artifact_ref,
            at: record.at.to_string(),
        }
    }

    fn action_row(record: ActionRecord) -> DesktopActionRow {
        DesktopActionRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            session_id: record_key_from_id(&record.session),
            observation_id: record.observation_id,
            action: record.action.into_json_value(),
            target: record.target.map(surrealdb::types::Value::into_json_value),
            outcome: record.outcome,
            latency_ms: record.latency_ms,
            at: record.at.to_string(),
        }
    }

    fn approval_row(record: ApprovalRecord) -> DesktopApprovalRow {
        DesktopApprovalRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            session_id: record_key_from_id(&record.session),
            review_id: record.review_id,
            summary: record.summary,
            decision: record.decision,
            principal: record.principal,
            at: record.at.to_string(),
        }
    }

    fn annotation_row(record: AnnotationRecord) -> DesktopAnnotationRow {
        DesktopAnnotationRow {
            record_id: record.record_id,
            owner_id: record.owner_id,
            session_id: record_key_from_id(&record.session),
            shapes: record.shapes.into_json_value(),
            at: record.at.to_string(),
        }
    }

    /// The record link for a session that exists in this owner's scope.
    async fn require_owned_session(&self, session_id: &str) -> Result<RecordId> {
        let session_id = bounded(session_id, "desktop session id", MAX_ID)?;
        if self.session(&session_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "desktop session",
                id: session_id,
            });
        }
        Ok(Self::link(&session_id))
    }
}

fn bounded(text: &str, field: &str, max: usize) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > max {
        return Err(PhoenixError::Invalid(format!(
            "{field} must contain 1..={max} bytes"
        )));
    }
    Ok(text.to_owned())
}

fn object(input: &serde_json::Value, field: &str) -> Result<()> {
    if input.is_object() {
        Ok(())
    } else {
        Err(PhoenixError::Invalid(format!(
            "{field} must be a JSON object"
        )))
    }
}

fn object_array(input: &serde_json::Value, field: &str) -> Result<()> {
    match input.as_array() {
        Some(items) if items.iter().all(serde_json::Value::is_object) => Ok(()),
        _ => Err(PhoenixError::Invalid(format!(
            "{field} must be a JSON array of objects"
        ))),
    }
}

fn artifact_reference(reference: Option<&str>) -> Result<Option<String>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let reference = reference.trim();
    if reference.is_empty()
        || reference.len() > MAX_ARTIFACT_REF
        || reference.chars().any(char::is_control)
    {
        return Err(PhoenixError::Invalid(
            "artifact_ref must be a bounded single-line reference to a recorded artifact".into(),
        ));
    }
    Ok(Some(reference.to_owned()))
}

fn page(limit: usize) -> Result<i64> {
    i64::try_from(limit.clamp(1, MAX_LIST_LIMIT)).map_err(|error| {
        PhoenixError::Invalid(format!("desktop list limit is out of range: {error}"))
    })
}

/// Whether the store accepts a lifecycle change from `from` to `to`.
///
/// This mirrors `phoenix_desktop_types::SessionState`'s transition table. The
/// storage layer sits below the desktop contracts and cannot call it, but a
/// transition the domain refuses must never be persisted, and `terminated` is
/// final.
fn transition_allowed(from: &str, to: &str) -> bool {
    matches!(
        (from, to),
        (
            SESSION_STATUS_IDLE | SESSION_STATUS_PAUSED | SESSION_STATUS_EDITING,
            SESSION_STATUS_ACTIVE | SESSION_STATUS_TERMINATED
        ) | (
            SESSION_STATUS_ACTIVE,
            SESSION_STATUS_PAUSED
                | SESSION_STATUS_REVIEWING
                | SESSION_STATUS_EDITING
                | SESSION_STATUS_TERMINATED
        ) | (
            SESSION_STATUS_REVIEWING,
            SESSION_STATUS_ACTIVE | SESSION_STATUS_EDITING | SESSION_STATUS_TERMINATED
        )
    )
}

#[async_trait]
impl DesktopRepository for SurrealDesktopRepository {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn DesktopRepository> {
        std::sync::Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn start_session(
        &self,
        session_id: &str,
        platform: &str,
        backend: &str,
        model_roles: &serde_json::Value,
    ) -> Result<DesktopSessionRow> {
        let session_id = bounded(session_id, "desktop session id", MAX_ID)?;
        let platform = platform.trim();
        if !PLATFORMS.contains(&platform) {
            return Err(PhoenixError::Invalid(format!(
                "desktop platform must be one of {PLATFORMS:?}"
            )));
        }
        let backend = bounded(backend, "desktop backend", MAX_BACKEND)?;
        object(model_roles, "model_roles")?;
        let rows: Vec<SessionRecord> = self
            .engine
            .query_with(
                r"
                CREATE type::record('desktop_session', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    platform: $platform,
                    backend: $backend,
                    started_at: time::now(),
                    ended_at: NONE,
                    status: $status,
                    model_roles: $model_roles
                } RETURN AFTER;
                ",
                vec![
                    ("id", value(session_id)),
                    ("owner", value(self.owner_id.clone())),
                    ("platform", value(platform.to_owned())),
                    ("backend", value(backend)),
                    ("status", value(SESSION_STATUS_ACTIVE.to_owned())),
                    ("model_roles", value(model_roles.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
            .map(Self::session_row)
            .ok_or_else(|| {
                PhoenixError::Storage("the desktop session was written and cannot be read".into())
            })
    }

    async fn session(&self, session_id: &str) -> Result<Option<DesktopSessionRow>> {
        let session_id = bounded(session_id, "desktop session id", MAX_ID)?;
        let rows: Vec<SessionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_session WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(session_id)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::session_row))
    }

    async fn update_session_status(
        &self,
        session_id: &str,
        status: &str,
    ) -> Result<DesktopSessionRow> {
        let session_id = bounded(session_id, "desktop session id", MAX_ID)?;
        let status = status.trim();
        if !SESSION_STATUSES.contains(&status) {
            return Err(PhoenixError::Invalid(format!(
                "desktop session status must be one of {SESSION_STATUSES:?}"
            )));
        }
        let current = self
            .session(&session_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "desktop session",
                id: session_id.clone(),
            })?;
        if current.status == SESSION_STATUS_TERMINATED {
            if status != SESSION_STATUS_TERMINATED {
                return Err(PhoenixError::Conflict(format!(
                    "desktop session {session_id} is terminated and cannot become {status}"
                )));
            }
            // Ending an ended session is a no-op: `ended_at` was stamped once
            // and a retried end must observe the same row.
            return Ok(current);
        }
        if !transition_allowed(&current.status, status) {
            return Err(PhoenixError::Conflict(format!(
                "desktop session {session_id} cannot transition from {} to {status}",
                current.status
            )));
        }
        // One transaction compares the prior state (so a concurrent change
        // cannot be overwritten), stamps `ended_at` at most once and, on
        // termination, invalidates every pending review of the session so a
        // terminated session can never be approved afterwards.
        let rows: Vec<SessionRecord> = self
            .engine
            .query_with_at(
                r"
                BEGIN TRANSACTION;
                LET $updated = UPDATE desktop_session
                    SET status = $status,
                        ended_at = IF $status = $terminated THEN (ended_at ?? time::now()) ELSE ended_at END
                    WHERE owner_id = $owner AND record_id = $id AND status = $current
                    RETURN AFTER;
                IF array::len($updated) > 0 {
                    IF $status = $terminated {
                        UPDATE desktop_approval SET decision = $expired, principal = $system
                            WHERE owner_id = $owner
                                AND session = type::record('desktop_session', $id)
                                AND decision = $pending;
                    };
                };
                SELECT * FROM desktop_session WHERE owner_id = $owner AND record_id = $id LIMIT 1;
                COMMIT TRANSACTION;
                ",
                vec![
                    ("status", value(status.to_owned())),
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(session_id.clone())),
                    ("current", value(current.status)),
                    ("terminated", value(SESSION_STATUS_TERMINATED.to_owned())),
                    ("expired", value(APPROVAL_EXPIRED.to_owned())),
                    ("system", value(SYSTEM_PRINCIPAL.to_owned())),
                    ("pending", value(APPROVAL_PENDING.to_owned())),
                ],
                3,
            )
            .await
            .map_err(Self::storage)?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "desktop session",
                id: session_id.clone(),
            })?;
        if row.status != status {
            return Err(PhoenixError::Conflict(format!(
                "desktop session {session_id} changed concurrently"
            )));
        }
        Ok(Self::session_row(row))
    }

    async fn end_session(&self, session_id: &str) -> Result<DesktopSessionRow> {
        self.update_session_status(session_id, SESSION_STATUS_TERMINATED)
            .await
    }

    async fn list_sessions(&self, limit: usize) -> Result<Vec<DesktopSessionRow>> {
        let rows: Vec<SessionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_session WHERE owner_id = $owner \
                 ORDER BY started_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("limit", value(page(limit)?)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::session_row).collect())
    }

    async fn record_observation(
        &self,
        session_id: &str,
        observation_id: i64,
        bounds: &serde_json::Value,
        monitors: &serde_json::Value,
        window: Option<&str>,
        artifact_ref: Option<&str>,
    ) -> Result<DesktopObservationRow> {
        let session = self.require_owned_session(session_id).await?;
        if observation_id < 0 {
            return Err(PhoenixError::Invalid(
                "an observation id must not be negative".into(),
            ));
        }
        object(bounds, "bounds")?;
        object_array(monitors, "monitors")?;
        let window = match window {
            Some(window) => Some(bounded(window, "window", MAX_WINDOW)?),
            None => None,
        };
        let artifact_ref = artifact_reference(artifact_ref)?;
        let record_id = Uuid::new_v4().to_string();
        let rows: Vec<ObservationRecord> = self
            .engine
            .query_with(
                r"
                CREATE type::record('desktop_observation', $record) CONTENT {
                    record_id: $record,
                    owner_id: $owner,
                    session: $session_link,
                    observation_id: $observation_id,
                    bounds: $bounds,
                    monitors: $monitors,
                    window: $window,
                    artifact_ref: $artifact_ref,
                    at: time::now()
                } RETURN AFTER;
                ",
                vec![
                    ("record", value(record_id)),
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("observation_id", value(observation_id)),
                    ("bounds", value(bounds.clone())),
                    ("monitors", value(monitors.clone())),
                    ("window", optional(window)),
                    ("artifact_ref", optional(artifact_ref)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
            .map(Self::observation_row)
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "the desktop observation was written and cannot be read".into(),
                )
            })
    }

    async fn list_observations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopObservationRow>> {
        let session = self.require_owned_session(session_id).await?;
        let rows: Vec<ObservationRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_observation WHERE owner_id = $owner AND session = $session_link \
                 ORDER BY observation_id ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("limit", value(page(limit)?)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::observation_row).collect())
    }

    async fn record_action(
        &self,
        session_id: &str,
        observation_id: i64,
        action: &serde_json::Value,
        target: Option<&serde_json::Value>,
        outcome: &str,
        latency_ms: Option<i64>,
    ) -> Result<DesktopActionRow> {
        let session = self.require_owned_session(session_id).await?;
        if observation_id < 0 {
            return Err(PhoenixError::Invalid(
                "an observation id must not be negative".into(),
            ));
        }
        object(action, "action")?;
        if let Some(target) = target {
            object(target, "target")?;
        }
        let outcome = bounded(outcome, "action outcome", MAX_OUTCOME)?;
        if latency_ms.is_some_and(|latency| latency < 0) {
            return Err(PhoenixError::Invalid(
                "action latency must not be negative".into(),
            ));
        }
        let record_id = Uuid::new_v4().to_string();
        let rows: Vec<ActionRecord> = self
            .engine
            .query_with(
                r"
                CREATE type::record('desktop_action', $record) CONTENT {
                    record_id: $record,
                    owner_id: $owner,
                    session: $session_link,
                    observation_id: $observation_id,
                    action: $action,
                    target: $target,
                    outcome: $outcome,
                    latency_ms: $latency_ms,
                    at: time::now()
                } RETURN AFTER;
                ",
                vec![
                    ("record", value(record_id)),
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("observation_id", value(observation_id)),
                    ("action", value(action.clone())),
                    ("target", optional(target.cloned())),
                    ("outcome", value(outcome)),
                    ("latency_ms", optional(latency_ms)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
            .map(Self::action_row)
            .ok_or_else(|| {
                PhoenixError::Storage("the desktop action was written and cannot be read".into())
            })
    }

    async fn list_actions(&self, session_id: &str, limit: usize) -> Result<Vec<DesktopActionRow>> {
        let session = self.require_owned_session(session_id).await?;
        let rows: Vec<ActionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_action WHERE owner_id = $owner AND session = $session_link \
                 ORDER BY at ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("limit", value(page(limit)?)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::action_row).collect())
    }

    async fn request_approval(
        &self,
        session_id: &str,
        review_id: i64,
        summary: &str,
        principal: &str,
    ) -> Result<DesktopApprovalRow> {
        let session = self.require_owned_session(session_id).await?;
        if review_id < 0 {
            return Err(PhoenixError::Invalid(
                "a review id must not be negative".into(),
            ));
        }
        let summary = bounded(summary, "approval summary", MAX_SUMMARY)?;
        let principal = bounded(principal, "approval principal", MAX_PRINCIPAL)?;
        let record_id = Uuid::new_v4().to_string();
        let rows: Vec<ApprovalRecord> = self
            .engine
            .query_with(
                r"
                CREATE type::record('desktop_approval', $record) CONTENT {
                    record_id: $record,
                    owner_id: $owner,
                    session: $session_link,
                    review_id: $review_id,
                    summary: $summary,
                    decision: $decision,
                    principal: $principal,
                    at: time::now()
                } RETURN AFTER;
                ",
                vec![
                    ("record", value(record_id)),
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("review_id", value(review_id)),
                    ("summary", value(summary)),
                    ("decision", value(APPROVAL_PENDING.to_owned())),
                    ("principal", value(principal)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
            .map(Self::approval_row)
            .ok_or_else(|| {
                PhoenixError::Storage("the desktop approval was written and cannot be read".into())
            })
    }

    async fn decide_approval(
        &self,
        session_id: &str,
        review_id: i64,
        decision: &str,
        principal: &str,
    ) -> Result<DesktopApprovalRow> {
        let session = self.require_owned_session(session_id).await?;
        let decision = decision.trim();
        if !APPROVAL_DECISIONS.contains(&decision) {
            return Err(PhoenixError::Invalid(format!(
                "an approval decision must be one of {APPROVAL_DECISIONS:?}"
            )));
        }
        let principal = bounded(principal, "approval principal", MAX_PRINCIPAL)?;
        let rows: Vec<ApprovalRecord> = self
            .engine
            .query_with(
                "UPDATE desktop_approval SET decision = $decision, principal = $principal \
                 WHERE owner_id = $owner AND session = $session_link AND review_id = $review_id \
                 AND decision = $pending RETURN AFTER;",
                vec![
                    ("decision", value(decision.to_owned())),
                    ("principal", value(principal)),
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("review_id", value(review_id)),
                    ("pending", value(APPROVAL_PENDING.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        if let Some(record) = rows.into_iter().next() {
            return Ok(Self::approval_row(record));
        }
        match self.approval(session_id, review_id).await? {
            Some(_) => Err(PhoenixError::Conflict(format!(
                "desktop approval {session_id}:{review_id} was already decided"
            ))),
            None => Err(PhoenixError::NotFound {
                entity: "desktop approval",
                id: format!("{session_id}:{review_id}"),
            }),
        }
    }

    async fn approval(
        &self,
        session_id: &str,
        review_id: i64,
    ) -> Result<Option<DesktopApprovalRow>> {
        let session_id = bounded(session_id, "desktop session id", MAX_ID)?;
        let rows: Vec<ApprovalRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_approval WHERE owner_id = $owner \
                 AND session = $session_link AND review_id = $review_id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(Self::link(&session_id))),
                    ("review_id", value(review_id)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::approval_row))
    }

    async fn list_approvals(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopApprovalRow>> {
        let session = self.require_owned_session(session_id).await?;
        let rows: Vec<ApprovalRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_approval WHERE owner_id = $owner AND session = $session_link \
                 ORDER BY at ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("limit", value(page(limit)?)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::approval_row).collect())
    }

    async fn record_annotation(
        &self,
        session_id: &str,
        shapes: &serde_json::Value,
    ) -> Result<DesktopAnnotationRow> {
        let session = self.require_owned_session(session_id).await?;
        object_array(shapes, "shapes")?;
        let record_id = Uuid::new_v4().to_string();
        let rows: Vec<AnnotationRecord> = self
            .engine
            .query_with(
                r"
                CREATE type::record('desktop_annotation', $record) CONTENT {
                    record_id: $record,
                    owner_id: $owner,
                    session: $session_link,
                    shapes: $shapes,
                    at: time::now()
                } RETURN AFTER;
                ",
                vec![
                    ("record", value(record_id)),
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("shapes", value(shapes.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
            .map(Self::annotation_row)
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "the desktop annotation was written and cannot be read".into(),
                )
            })
    }

    async fn list_annotations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopAnnotationRow>> {
        let session = self.require_owned_session(session_id).await?;
        let rows: Vec<AnnotationRecord> = self
            .engine
            .query_with(
                "SELECT * FROM desktop_annotation WHERE owner_id = $owner AND session = $session_link \
                 ORDER BY at ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session_link", value(session)),
                    ("limit", value(page(limit)?)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::annotation_row).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{APPROVAL_APPROVED, APPROVAL_CANCELLED, APPROVAL_DENIED};

    /// Tests return typed errors instead of panicking, so a failing step names
    /// itself and every assertion stays a real check.
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    async fn repository(
        owner: &str,
    ) -> Result<(SurrealEngine, SurrealDesktopRepository), Box<dyn std::error::Error>> {
        let engine = SurrealEngine::open_isolated().await?;
        let repository = SurrealDesktopRepository::new(engine.clone(), owner.to_owned());
        Ok((engine, repository))
    }

    fn roles() -> serde_json::Value {
        serde_json::json!({"planner": "model-a", "verifier": "model-b"})
    }

    fn bounds() -> serde_json::Value {
        serde_json::json!({"x": 0, "y": 0, "width": 1920, "height": 1080})
    }

    fn monitors() -> serde_json::Value {
        serde_json::json!([{"id": "primary", "bounds": bounds()}])
    }

    async fn start(
        repository: &SurrealDesktopRepository,
        session_id: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        repository
            .start_session(session_id, "windows", "win32", &roles())
            .await?;
        Ok(())
    }

    #[tokio::test]
    async fn session_round_trips_and_terminates_once() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        let started = repository
            .start_session("session-1", "windows", "win32", &roles())
            .await?;
        assert_eq!(started.record_id, "session-1");
        assert_eq!(started.owner_id, "owner-a");
        assert_eq!(started.platform, "windows");
        assert_eq!(started.backend, "win32");
        assert_eq!(started.status, SESSION_STATUS_ACTIVE);
        assert_eq!(started.ended_at, None);
        assert_eq!(started.model_roles, roles());

        assert!(
            repository
                .update_session_status("session-1", SESSION_STATUS_IDLE)
                .await
                .is_err(),
            "an active session cannot go back to idle"
        );

        let paused = repository
            .update_session_status("session-1", SESSION_STATUS_PAUSED)
            .await?;
        assert_eq!(paused.status, SESSION_STATUS_PAUSED);
        assert_eq!(paused.ended_at, None);
        assert!(
            repository
                .update_session_status("session-1", SESSION_STATUS_REVIEWING)
                .await
                .is_err(),
            "a paused session resumes only to active"
        );

        let ended = repository.end_session("session-1").await?;
        assert_eq!(ended.status, SESSION_STATUS_TERMINATED);
        let ended_at = ended.ended_at.clone();
        assert!(ended_at.is_some(), "ending stamps ended_at");

        let again = repository.end_session("session-1").await?;
        assert_eq!(again, ended, "ending is idempotent");
        assert_eq!(again.ended_at, ended_at, "ended_at is stamped once");

        assert_eq!(repository.session("session-1").await?, Some(again));
        assert_eq!(repository.list_sessions(10).await?.len(), 1);
        assert!(repository
            .update_session_status("session-1", "bogus")
            .await
            .is_err());
        assert!(repository
            .update_session_status("missing", "active")
            .await
            .is_err());
        assert!(
            repository
                .update_session_status("session-1", SESSION_STATUS_ACTIVE)
                .await
                .is_err(),
            "a terminated session cannot be reactivated"
        );
        assert!(
            repository
                .update_session_status("session-1", SESSION_STATUS_PAUSED)
                .await
                .is_err(),
            "a terminated session cannot be re-statused"
        );
        assert!(repository
            .start_session("session-2", "plan9", "x11", &roles())
            .await
            .is_err());
        assert!(repository
            .start_session(
                "session-2",
                "windows",
                "win32",
                &serde_json::json!(["not", "object"])
            )
            .await
            .is_err());
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_session_record_id_is_rejected() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        start(&repository, "dup").await?;
        let duplicate = repository
            .start_session("dup", "linux", "x11", &roles())
            .await;
        assert!(duplicate.is_err(), "record_id is unique");
        let stored = repository
            .session("dup")
            .await?
            .ok_or("the first session exists")?;
        assert_eq!(stored.platform, "windows", "the first row is unchanged");
        Ok(())
    }

    #[tokio::test]
    async fn observation_round_trips_as_metadata_only() -> TestResult {
        let (engine, repository) = repository("owner-a").await?;
        start(&repository, "s1").await?;
        let recorded = repository
            .record_observation(
                "s1",
                1,
                &bounds(),
                &monitors(),
                Some("Phoenix"),
                Some("artifacts://desktop/s1/obs-1.png"),
            )
            .await?;
        assert_eq!(recorded.session_id, "s1");
        assert_eq!(recorded.observation_id, 1);
        assert_eq!(recorded.bounds, bounds());
        assert_eq!(recorded.monitors, monitors());
        assert_eq!(recorded.window.as_deref(), Some("Phoenix"));
        assert_eq!(
            recorded.artifact_ref.as_deref(),
            Some("artifacts://desktop/s1/obs-1.png")
        );

        // The table is SCHEMAFULL: a frame/blob field cannot be stored at all.
        let with_frame = engine
            .execute_with(
                "CREATE type::record('desktop_observation', $id) CONTENT { \
                 record_id: $id, owner_id: $owner, \
                 session: type::record('desktop_session', 's1'), observation_id: 2, \
                 bounds: {}, monitors: [], window: NONE, artifact_ref: NONE, \
                 at: time::now(), frame: 'AAAA' };",
                vec![("id", value("raw-frame")), ("owner", value("owner-a"))],
            )
            .await;
        assert!(
            with_frame.is_err(),
            "a frame field must be rejected by the schema"
        );

        // artifact_ref is bounded: a payload-sized reference is rejected.
        let oversized = "a".repeat(MAX_ARTIFACT_REF + 1);
        let with_blob = engine
            .execute_with(
                "CREATE type::record('desktop_observation', $id) CONTENT { \
                 record_id: $id, owner_id: $owner, \
                 session: type::record('desktop_session', 's1'), observation_id: 3, \
                 bounds: {}, monitors: [], window: NONE, artifact_ref: $reference, \
                 at: time::now() };",
                vec![
                    ("id", value("raw-blob")),
                    ("owner", value("owner-a")),
                    ("reference", value(oversized.clone())),
                ],
            )
            .await;
        assert!(with_blob.is_err(), "artifact_ref is a pointer, not payload");

        // The repository refuses the same payload before it reaches the store.
        assert!(repository
            .record_observation("s1", 4, &bounds(), &monitors(), None, Some(&oversized))
            .await
            .is_err());
        assert!(
            repository
                .record_observation("s1", 5, &serde_json::json!([]), &monitors(), None, None)
                .await
                .is_err(),
            "bounds must be an object"
        );
        let oversized_window = "w".repeat(MAX_WINDOW + 1);
        assert!(
            repository
                .record_observation(
                    "s1",
                    6,
                    &bounds(),
                    &monitors(),
                    Some(&oversized_window),
                    None
                )
                .await
                .is_err(),
            "a window title is bounded"
        );
        assert!(
            repository
                .record_observation("s1", 7, &bounds(), &serde_json::json!([7]), None, None)
                .await
                .is_err(),
            "monitors must be an array of objects"
        );
        assert!(
            repository
                .record_observation("s1", 8, &bounds(), &monitors(), None, Some("artifacts\n/x"))
                .await
                .is_err(),
            "artifact_ref is a single-line reference"
        );
        assert_eq!(repository.list_observations("s1", 10).await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn action_round_trips_with_target_and_latency() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        start(&repository, "s1").await?;
        let action = serde_json::json!({"kind": "click", "button": "left"});
        let target = serde_json::json!({"kind": "point", "x": 10, "y": 20});
        let recorded = repository
            .record_action("s1", 1, &action, Some(&target), "ok", Some(12))
            .await?;
        assert_eq!(recorded.session_id, "s1");
        assert_eq!(recorded.action, action);
        assert_eq!(recorded.target, Some(target));
        assert_eq!(recorded.outcome, "ok");
        assert_eq!(recorded.latency_ms, Some(12));

        assert!(repository
            .record_action("s1", 1, &action, None, "", None)
            .await
            .is_err());
        assert!(repository
            .record_action("s1", 1, &action, None, "ok", Some(-1))
            .await
            .is_err());
        assert!(repository
            .record_action("s1", 1, &serde_json::json!("click"), None, "ok", None)
            .await
            .is_err());
        assert!(repository
            .record_action(
                "s1",
                1,
                &action,
                Some(&serde_json::json!([1, 2])),
                "ok",
                None
            )
            .await
            .is_err());
        assert_eq!(repository.list_actions("s1", 10).await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn approval_transitions_are_one_way() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        start(&repository, "s1").await?;
        let pending = repository
            .request_approval("s1", 7, "click Delete", "agent")
            .await?;
        assert_eq!(pending.decision, APPROVAL_PENDING);
        assert_eq!(pending.principal, "agent");

        let approved = repository
            .decide_approval("s1", 7, APPROVAL_APPROVED, "local-user")
            .await?;
        assert_eq!(approved.decision, APPROVAL_APPROVED);
        assert_eq!(approved.principal, "local-user");
        assert!(
            repository
                .decide_approval("s1", 7, APPROVAL_DENIED, "local-user")
                .await
                .is_err(),
            "a decided approval cannot transition again"
        );

        repository
            .request_approval("s1", 8, "type password", "agent")
            .await?;
        let denied = repository
            .decide_approval("s1", 8, APPROVAL_DENIED, "local-user")
            .await?;
        assert_eq!(denied.decision, APPROVAL_DENIED);
        assert!(repository
            .decide_approval("s1", 8, APPROVAL_PENDING, "local-user")
            .await
            .is_err());
        assert!(
            repository
                .request_approval("s1", 8, "duplicate review id", "agent")
                .await
                .is_err(),
            "a review id is unique within a session"
        );
        assert_eq!(
            repository.approval("s1", 7).await?.map(|row| row.decision),
            Some(APPROVAL_APPROVED.to_owned())
        );
        assert_eq!(repository.list_approvals("s1", 10).await?.len(), 2);
        Ok(())
    }

    #[tokio::test]
    async fn terminating_a_session_expires_pending_approvals() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        start(&repository, "s1").await?;
        repository
            .request_approval("s1", 9, "click Save", "agent")
            .await?;
        repository.end_session("s1").await?;
        let expired = repository
            .approval("s1", 9)
            .await?
            .ok_or("the approval exists")?;
        assert_eq!(
            expired.decision, APPROVAL_EXPIRED,
            "termination expires a pending review"
        );
        assert!(
            repository
                .decide_approval("s1", 9, APPROVAL_APPROVED, "local-user")
                .await
                .is_err(),
            "an expired approval cannot be decided"
        );
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_decisions_apply_once() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        start(&repository, "s1").await?;
        repository
            .request_approval("s1", 11, "click Save", "agent")
            .await?;
        let (approved, cancelled) = tokio::join!(
            repository.decide_approval("s1", 11, APPROVAL_APPROVED, "local-user"),
            repository.decide_approval("s1", 11, APPROVAL_CANCELLED, "agent")
        );
        assert_ne!(
            approved.is_ok(),
            cancelled.is_ok(),
            "exactly one concurrent decision wins"
        );
        let stored = repository
            .approval("s1", 11)
            .await?
            .ok_or("the approval exists")?;
        assert!(
            stored.decision == APPROVAL_APPROVED || stored.decision == APPROVAL_CANCELLED,
            "the stored decision is the winner"
        );
        Ok(())
    }

    #[tokio::test]
    async fn annotation_round_trips() -> TestResult {
        let (_engine, repository) = repository("owner-a").await?;
        start(&repository, "s1").await?;
        let shapes = serde_json::json!([
            {"kind": "box", "x": 1, "y": 2, "w": 3, "h": 4},
            {"kind": "label", "text": "Confirm"}
        ]);
        let recorded = repository.record_annotation("s1", &shapes).await?;
        assert_eq!(recorded.session_id, "s1");
        assert_eq!(recorded.shapes, shapes);
        assert!(repository
            .record_annotation("s1", &serde_json::json!(["not-an-object"]))
            .await
            .is_err());
        assert_eq!(repository.list_annotations("s1", 10).await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn records_are_owner_scoped() -> TestResult {
        let (engine, owner_a) = repository("owner-a").await?;
        let owner_b = SurrealDesktopRepository::new(engine, "owner-b");
        start(&owner_a, "s1").await?;

        assert_eq!(owner_b.session("s1").await?, None);
        assert_eq!(owner_b.list_sessions(10).await?, vec![]);
        assert!(
            owner_b
                .update_session_status("s1", SESSION_STATUS_PAUSED)
                .await
                .is_err(),
            "another owner cannot change the session"
        );
        assert!(
            owner_b.end_session("s1").await.is_err(),
            "another owner cannot end the session"
        );

        owner_a
            .record_observation("s1", 1, &bounds(), &monitors(), None, None)
            .await?;
        assert!(
            owner_b.list_observations("s1", 10).await.is_err(),
            "another owner cannot list observations"
        );
        assert!(
            owner_b
                .record_observation("s1", 2, &bounds(), &monitors(), None, None)
                .await
                .is_err(),
            "another owner cannot append to the session"
        );

        owner_a
            .record_action(
                "s1",
                1,
                &serde_json::json!({"kind": "click"}),
                None,
                "ok",
                None,
            )
            .await?;
        assert!(owner_b.list_actions("s1", 10).await.is_err());
        assert!(owner_b
            .record_action(
                "s1",
                2,
                &serde_json::json!({"kind": "click"}),
                None,
                "ok",
                None,
            )
            .await
            .is_err());

        owner_a
            .request_approval("s1", 7, "click Delete", "agent")
            .await?;
        assert!(owner_b
            .decide_approval("s1", 7, APPROVAL_APPROVED, "owner-b")
            .await
            .is_err());
        assert_eq!(owner_b.approval("s1", 7).await?, None);
        assert!(owner_b.list_approvals("s1", 10).await.is_err());
        assert!(owner_b
            .request_approval("s1", 8, "click Delete", "owner-b")
            .await
            .is_err());

        owner_a
            .record_annotation("s1", &serde_json::json!([{"kind": "box"}]))
            .await?;
        assert!(owner_b.list_annotations("s1", 10).await.is_err());
        assert!(owner_b
            .record_annotation("s1", &serde_json::json!([{"kind": "box"}]))
            .await
            .is_err());

        let scoped = owner_a.scoped_to("owner-a");
        assert_eq!(scoped.list_sessions(10).await?.len(), 1);
        let other_scope = owner_a.scoped_to("owner-b");
        assert_eq!(other_scope.list_sessions(10).await?, vec![]);
        Ok(())
    }

    #[tokio::test]
    async fn schema_assertions_reject_invalid_rows() -> TestResult {
        let (engine, _repository) = repository("owner-a").await?;
        let bad_status = engine
            .execute_with(
                "CREATE type::record('desktop_session', $id) CONTENT { \
                 record_id: $id, owner_id: $owner, platform: 'windows', backend: 'win32', \
                 started_at: time::now(), status: 'bogus', model_roles: {} };",
                vec![("id", value("bad-status")), ("owner", value("owner-a"))],
            )
            .await;
        assert!(bad_status.is_err(), "status is asserted");

        let bad_platform = engine
            .execute_with(
                "CREATE type::record('desktop_session', $id) CONTENT { \
                 record_id: $id, owner_id: $owner, platform: 'plan9', backend: 'win32', \
                 started_at: time::now(), status: 'active', model_roles: {} };",
                vec![("id", value("bad-platform")), ("owner", value("owner-a"))],
            )
            .await;
        assert!(bad_platform.is_err(), "platform is asserted");
        Ok(())
    }
}
