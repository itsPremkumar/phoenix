use crate::{ChildRunActivity, EventRow, RunRecoverySummary, RunRepository, RunRow};
use async_trait::async_trait;
use phoenix_core::{EventId, PhoenixError, Result, RunId, ThreadId};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey};

use super::common::storage_error;
use crate::engine::value;
use crate::{RunEventRecord, RunRecord, SurrealCoreStore};

/// The run-row columns list queries project: every field `RunRow` carries
/// except the large `input`/`output` blobs, which only the lists whose callers
/// read them add back. Single-run detail reads (`get_run`) keep `SELECT *`.
const RUN_LIST_FIELDS: &str = "id, record_id, owner_id, thread_id, goal_id, \
     parent_run_id, agent_id, state, error, failure_class, model, created_at, \
     started_at, ended_at, steps, tokens_in, tokens_out, cost_micros, \
     cancel_requested, checkpoint";

#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RunOutcomeCount {
    total: i64,
}

/// Wire shape of a `recipe_runs` record. `RecipeRunRow` deliberately carries no
/// serde/SurrealValue derives, so it is converted to and from this DTO at the
/// repository boundary.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RecipeRunRecord {
    id: RecordId,
    owner_id: String,
    recipe_name: String,
    thread_id: String,
    plan: String,
    steps: String,
    state: String,
    output: Option<String>,
    error: Option<String>,
    max_attempts: i64,
    created_at: String,
    updated_at: Option<String>,
    ended_at: Option<String>,
}

#[derive(Clone)]
pub struct SurrealRunRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealRunRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);

    fn key(key: &RecordIdKey) -> String {
        super::common::record_key_from_key_ref(key)
    }

    /// Map a stored run to its row DTO.
    ///
    /// List projections omit the large `input`/`output` blobs (see
    /// [`RUN_LIST_FIELDS`]), so a listed row carries `input: ""` and
    /// `output: None`; single-run detail reads and child-run activity keep the
    /// full values. No list consumer reads `input`.
    fn run_row(run: RunRecord) -> RunRow {
        RunRow {
            id: run.record_id,
            thread_id: run
                .thread_id
                .map(|id| Self::key(&id.key))
                .unwrap_or_default(),
            goal_id: run.goal_id.map(|id| Self::key(&id.key)),
            parent_run_id: run.parent_run_id.map(|id| Self::key(&id.key)),
            agent_id: run.agent_id,
            state: run.state,
            input: run.input.unwrap_or_default(),
            output: run.output,
            error: run.error,
            model: run.model,
            created_at: run.created_at.to_string(),
            started_at: Some(run.started_at.to_string()),
            ended_at: run.ended_at.map(|time| time.to_string()),
            steps: run.steps,
            tokens_in: run.tokens_in,
            tokens_out: run.tokens_out,
            cost_micros: run.cost_micros,
            cancel_requested: run.cancel_requested,
            checkpoint: run.checkpoint,
            failure_class: run.failure_class,
        }
    }

    fn event_row(event: RunEventRecord) -> EventRow {
        let data = event
            .payload
            .as_deref()
            .and_then(|payload| serde_json::from_str::<serde_json::Value>(payload).ok())
            .unwrap_or(serde_json::Value::Null);
        let payload = data
            .get("payload")
            .map(|payload| match payload {
                serde_json::Value::String(payload) => payload.clone(),
                payload => payload.to_string(),
            })
            .unwrap_or_else(|| {
                if data.is_null() {
                    "null".to_string()
                } else {
                    data.to_string()
                }
            });
        EventRow {
            id: event.record_id,
            run_id: Self::key(&event.run_id.key),
            seq: event.seq,
            kind: event.kind,
            severity: data
                .get("severity")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("info")
                .to_string(),
            message: data
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
            payload,
            created_at: event.created_at.to_string(),
        }
    }

    fn recipe_run_row(record: RecipeRunRecord) -> crate::RecipeRunRow {
        crate::RecipeRunRow {
            id: super::common::record_key_from_id(&record.id),
            recipe_name: record.recipe_name,
            thread_id: record.thread_id,
            plan: record.plan,
            steps: record.steps,
            state: record.state,
            output: record.output,
            error: record.error,
            max_attempts: record.max_attempts,
            created_at: record.created_at,
            updated_at: record.updated_at,
            ended_at: record.ended_at,
        }
    }
}

#[derive(surrealdb::types::SurrealValue)]
struct ProgressEventCursor {
    seq: i64,
    created_at: Option<Datetime>,
}

#[derive(surrealdb::types::SurrealValue)]
struct HeartbeatCursor {
    created_at: Option<Datetime>,
}

#[derive(surrealdb::types::SurrealValue)]
struct ProgressSeq {
    seq: i64,
}

#[derive(surrealdb::types::SurrealValue)]
struct ProgressRunOwner {
    owner_id: String,
}

#[async_trait]
impl RunRepository for SurrealRunRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn recover_in_flight_runs(&self) -> Result<RunRecoverySummary> {
        self.core
            .recover_all_in_flight_runs()
            .await
            .map_err(storage_error)
    }

    async fn claim_run_lease(
        &self,
        id: RunId,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> Result<bool> {
        self.core
            .claim_run_lease_for_owner(&id.to_string(), &self.owner_id, lease_owner, ttl)
            .await
            .map_err(storage_error)
    }

    async fn renew_run_lease(
        &self,
        id: RunId,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> Result<bool> {
        self.core
            .renew_run_lease_for_owner(&id.to_string(), &self.owner_id, lease_owner, ttl)
            .await
            .map_err(storage_error)
    }

    async fn release_run_lease(&self, id: RunId, lease_owner: &str) -> Result<()> {
        self.core
            .release_run_lease_for_owner(&id.to_string(), &self.owner_id, lease_owner)
            .await
            .map_err(storage_error)
    }

    async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()> {
        let parent_run_id = parent_run_id.map(|parent| parent.to_string());
        self.core
            .create_run_with_parent_for_owner(
                &id.to_string(),
                &self.owner_id,
                &thread_id.to_string(),
                input,
                parent_run_id.as_deref(),
            )
            .await
            .map_err(storage_error)
    }

    async fn get_run(&self, id: RunId) -> Result<Option<RunRow>> {
        self.core
            .get_run_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)
            .map(|run| run.map(Self::run_row))
    }

    async fn list_runs(&self, limit: usize) -> Result<Vec<RunRow>> {
        let statement = format!(
            "SELECT {RUN_LIST_FIELDS} FROM run WHERE owner_id = $owner \
             ORDER BY created_at DESC LIMIT $limit;"
        );
        let rows: Vec<RunRecord> = self
            .core
            .engine()
            .query_with(
                &statement,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("limit", value(limit.clamp(1, 10_000) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::run_row).collect())
    }

    async fn list_runs_for_thread(&self, thread_id: ThreadId, limit: usize) -> Result<Vec<RunRow>> {
        let thread_id_string = thread_id.to_string();
        if self
            .core
            .get_thread_for_owner(&thread_id_string, &self.owner_id)
            .await
            .map_err(storage_error)?
            .is_none()
        {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id_string,
            });
        }

        let statement = format!(
            // The thread-runs API response includes the run output, so this
            // list keeps `output` (but not `input`).
            "SELECT {RUN_LIST_FIELDS}, output FROM run WHERE thread_id = $thread \
             AND owner_id = $owner ORDER BY created_at DESC LIMIT $limit;"
        );
        let rows: Vec<RunRecord> = self
            .core
            .engine()
            .query_with(
                &statement,
                vec![
                    (
                        "thread",
                        value(RecordId::new("thread", thread_id.to_string())),
                    ),
                    ("owner", value(self.owner_id.clone())),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::run_row).collect())
    }

    async fn list_active_runs(&self) -> Result<Vec<RunRow>> {
        let statement = format!(
            "SELECT {RUN_LIST_FIELDS} FROM run WHERE owner_id = $owner \
             AND state NOT IN ['completed','failed','cancelled'] \
             ORDER BY created_at DESC;"
        );
        let rows: Vec<RunRecord> = self
            .core
            .engine()
            .query_with(&statement, vec![("owner", value(self.owner_id.clone()))])
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::run_row).collect())
    }

    async fn count_run_outcomes(&self) -> Result<(i64, i64)> {
        let completed: Vec<RunOutcomeCount> = self
            .core
            .engine()
            .query_with(
                "SELECT count() AS total FROM run WHERE owner_id = $owner AND state = 'completed' GROUP ALL;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(storage_error)?;
        let unsuccessful: Vec<RunOutcomeCount> = self
            .core
            .engine()
            .query_with(
                "SELECT count() AS total FROM run WHERE owner_id = $owner AND state IN ['failed','cancelled'] GROUP ALL;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(storage_error)?;
        Ok((
            completed.first().map_or(0, |row| row.total),
            unsuccessful.first().map_or(0, |row| row.total),
        ))
    }

    async fn count_runs(&self) -> Result<usize> {
        let rows: Vec<RunOutcomeCount> = self
            .core
            .engine()
            .query_with(
                "SELECT count() AS total FROM run WHERE owner_id = $owner GROUP ALL;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.first().map_or(0, |row| row.total.max(0) as usize))
    }

    async fn set_run_agent(&self, id: RunId, agent_id: &str) -> Result<()> {
        self.core
            .set_run_agent_for_owner(&id.to_string(), &self.owner_id, agent_id)
            .await
            .map_err(storage_error)
    }

    async fn set_run_model(&self, id: RunId, model: &str) -> Result<()> {
        if model.trim().is_empty() || model.len() > 512 || model == "unconfigured" {
            return Err(PhoenixError::Invalid(
                "run model must name a configured model".into(),
            ));
        }
        let rows: Vec<RunRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE $run SET model = $model WHERE owner_id = $owner \
             AND (model = $model OR (model = NONE AND state IN ['created','ready'])) RETURN AFTER;",
                vec![
                    ("run", value(RecordId::new("run", id.to_string()))),
                    ("owner", value(self.owner_id.clone())),
                    ("model", value(model.to_string())),
                ],
            )
            .await
            .map_err(storage_error)?;
        if rows.len() != 1 || rows[0].model.as_deref() != Some(model) {
            return Err(PhoenixError::Invalid(
                "run model could not be bound: the run is missing, no longer admitting work, or already selected another model".into(),
            ));
        }
        Ok(())
    }

    async fn classify_run_failure(&self, id: RunId, class: &str) -> Result<bool> {
        self.core
            .classify_run_failure_for_owner(&id.to_string(), &self.owner_id, class)
            .await
            .map_err(storage_error)
    }

    async fn transition_state(
        &self,
        id: RunId,
        next_state: phoenix_core::RunState,
        error: Option<&str>,
    ) -> Result<()> {
        self.core
            .transition_run_state_for_owner(
                &id.to_string(),
                &self.owner_id,
                next_state.as_str(),
                error,
            )
            .await
            .map_err(storage_error)
    }

    async fn complete_run_with_output(&self, id: RunId, output: &str) -> Result<()> {
        self.core
            .complete_run_with_output_for_owner(&id.to_string(), &self.owner_id, output)
            .await
            .map_err(storage_error)
    }

    async fn request_run_cancellation(&self, id: RunId) -> Result<()> {
        self.core
            .request_run_cancellation_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)
    }

    async fn append_event(&self, event: &EventRow) -> Result<i64> {
        let payload = serde_json::json!({
            "severity": event.severity,
            "message": event.message,
            "payload": event.payload,
        })
        .to_string();
        let created_at = event
            .created_at
            .parse::<Datetime>()
            .unwrap_or_else(|_| Datetime::now());
        let record = RunEventRecord {
            id: self.core.event_record_id(&event.id),
            record_id: event.id.clone(),
            owner_id: self.owner_id.clone(),
            run_id: self.core.run_record_id(&event.run_id),
            seq: event.seq,
            kind: event.kind.clone(),
            payload: Some(payload),
            created_at,
        };
        self.core
            .append_run_event_next(&record)
            .await
            .map_err(storage_error)
    }

    async fn list_events_after(
        &self,
        id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>> {
        if after_seq < 0 {
            return Err(PhoenixError::Invalid(
                "event cursor must be non-negative".into(),
            ));
        }
        self.core
            .list_run_events_for_owner(&id.to_string(), &self.owner_id, after_seq, limit.min(1000))
            .await
            .map_err(storage_error)
            .map(|events| events.into_iter().map(Self::event_row).collect())
    }

    async fn latest_event_seq(&self, id: RunId) -> Result<i64> {
        self.core
            .latest_run_event_seq_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)
    }

    async fn latest_event_kind(&self, id: RunId, kind: &str) -> Result<Option<EventRow>> {
        self.core
            .latest_run_event_kind_for_owner(&id.to_string(), &self.owner_id, kind)
            .await
            .map_err(storage_error)
            .map(|event| event.map(Self::event_row))
    }

    async fn is_resumable_root_chat(&self, id: RunId) -> Result<bool> {
        self.core
            .is_resumable_root_chat_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)
    }

    async fn is_resumable_subagent(&self, id: RunId) -> Result<bool> {
        self.core
            .is_resumable_subagent_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)
    }

    async fn list_child_run_activity(
        &self,
        id: RunId,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        if self.get_run(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        let children: Vec<RunRecord> = self.core.engine().query_with(
            // Child-run DTOs surface `input`/`output` to the runs API, so this
            // list keeps `SELECT *`.
            "SELECT * FROM run WHERE parent_run_id = $parent AND owner_id = $owner ORDER BY created_at ASC LIMIT $limit;",
            vec![
                ("parent", surrealdb::types::Value::from_t(surrealdb::types::RecordId::new("run", id.to_string()))),
                ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
                ("limit", surrealdb::types::Value::from_t(limit.clamp(1, 128) as i64)),
            ],
        ).await.map_err(storage_error)?;
        let mut activities = Vec::with_capacity(children.len());
        for child in children {
            let run = Self::run_row(child);
            let progress = self
                .core
                .list_run_events_for_owner(&run.id, &self.owner_id, 0, 256)
                .await
                .map_err(storage_error)?
                .into_iter()
                .filter(|event| event.kind == "agent.progress")
                .max_by_key(|event| event.seq);
            activities.push(ChildRunActivity {
                run,
                latest_progress_payload: progress.as_ref().and_then(|event| event.payload.clone()),
                latest_progress_at: progress.map(|event| event.created_at.to_string()),
            });
        }
        Ok(activities)
    }

    async fn list_child_run_activity_page(
        &self,
        id: RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        if self.get_run(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: id.to_string(),
            });
        }
        let cursor = after
            .map(|(created_at, child_id)| {
                let created_at = created_at.parse::<Datetime>().map_err(|error| {
                    PhoenixError::Invalid(format!("invalid child-run timestamp cursor: {error}"))
                })?;
                Ok::<_, PhoenixError>((created_at, child_id.to_string()))
            })
            .transpose()?;
        let mut children: Vec<RunRecord> = self.core.engine().query_with(
            // Same as `list_child_run_activity`: the child-run DTO carries
            // `input`/`output`.
            "SELECT * FROM run WHERE parent_run_id = $parent AND owner_id = $owner AND ($has_cursor = false OR created_at > $cursor_created OR (created_at = $cursor_created AND record_id > $cursor_id)) ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
            vec![
                ("parent", surrealdb::types::Value::from_t(surrealdb::types::RecordId::new("run", id.to_string()))),
                ("owner", surrealdb::types::Value::from_t(self.owner_id.clone())),
                ("has_cursor", surrealdb::types::Value::from_t(cursor.is_some())),
                ("cursor_created", surrealdb::types::Value::from_t(cursor.as_ref().map(|(created_at, _)| *created_at).unwrap_or_else(Datetime::now))),
                ("cursor_id", surrealdb::types::Value::from_t(cursor.as_ref().map(|(_, child_id)| child_id.clone()).unwrap_or_default())),
                ("limit", surrealdb::types::Value::from_t(limit.clamp(1, 128) as i64)),
            ],
        ).await.map_err(storage_error)?;
        children.sort_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.record_id.cmp(&right.record_id))
        });
        let mut activities = Vec::with_capacity(children.len());
        for child in children {
            let run = Self::run_row(child);
            let progress = self
                .core
                .list_run_events_for_owner(&run.id, &self.owner_id, 0, 256)
                .await
                .map_err(storage_error)?
                .into_iter()
                .filter(|event| event.kind == "agent.progress")
                .max_by_key(|event| event.seq);
            activities.push(ChildRunActivity {
                run,
                latest_progress_payload: progress.as_ref().and_then(|event| event.payload.clone()),
                latest_progress_at: progress.map(|event| event.created_at.to_string()),
            });
        }
        Ok(activities)
    }

    async fn append_agent_progress(&self, id: RunId, note: &str) -> Result<bool> {
        const MAX_NOTE_BYTES: usize = 1024;
        const MAX_NOTES_PER_RUN: usize = 32;
        const MIN_INTERVAL_MS: i64 = 1000;
        if note.trim().is_empty() || note.len() > MAX_NOTE_BYTES {
            return Err(PhoenixError::Invalid(format!(
                "progress note must contain 1..={MAX_NOTE_BYTES} non-whitespace bytes"
            )));
        }

        let owner = self.owner_id.clone();
        let run_id = id.to_string();
        let event_id = EventId::new().to_string();
        let payload = serde_json::json!({ "note": note }).to_string();
        self.core
            .engine()
            .transaction_with_retry(move || {
                let owner = owner.clone();
                let run_id = run_id.clone();
                let event_id = event_id.clone();
                let payload = payload.clone();
                move |transaction| {
                Box::pin(async move {
                    let run_record = RecordId::new("run", run_id.clone());
                    let mut run_response = transaction
                        .query("SELECT owner_id FROM $run;")
                        .bind(("run", value(run_record.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let runs: Vec<ProgressRunOwner> = run_response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if runs.first().is_none_or(|run| run.owner_id != owner) {
                        return Err(crate::SurrealError::Record("run not found".into()));
                    }

                    let mut progress_response = transaction
                        .query("SELECT seq, created_at FROM run_event WHERE run_id = $run AND owner_id = $owner AND kind = 'agent.progress' ORDER BY seq DESC LIMIT 32;")
                        .bind(("run", value(run_record.clone())))
                        .bind(("owner", value(owner.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let progress: Vec<ProgressEventCursor> = progress_response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if progress.len() >= MAX_NOTES_PER_RUN {
                        return Ok(false);
                    }
                    if let Some(last) = progress.first().and_then(|event| event.created_at.as_ref()) {
                        let last = last.to_string();
                        if chrono::DateTime::parse_from_rfc3339(&last)
                            .ok()
                            .is_some_and(|last| {
                                (chrono::Utc::now() - last.with_timezone(&chrono::Utc))
                                    .num_milliseconds()
                                    < MIN_INTERVAL_MS
                            })
                        {
                            return Ok(false);
                        }
                    }

                    let mut latest_response = transaction
                        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(run_record.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let latest: Vec<ProgressSeq> = latest_response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let seq = latest.first().map_or(1, |event| event.seq + 1);
                    let record = RunEventRecord {
                        id: RecordId::new("run_event", event_id.clone()),
                        record_id: event_id,
                        owner_id: owner,
                        run_id: run_record,
                        seq,
                        kind: "agent.progress".to_owned(),
                        payload: Some(
                            serde_json::json!({
                                "severity": "info",
                                "message": "Delegated agent progress",
                                "payload": payload,
                            })
                            .to_string(),
                        ),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(record.id.clone())))
                        .bind(("event", value(record)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    Ok(true)
                })
                }
            })
            .await
            .map_err(storage_error)
    }

    async fn append_agent_heartbeat(&self, id: RunId, note: &str) -> Result<bool> {
        const MAX_NOTE_BYTES: usize = 1024;
        const MIN_INTERVAL_MS: i64 = 1000;
        if note.trim().is_empty() || note.len() > MAX_NOTE_BYTES {
            return Err(PhoenixError::Invalid(format!(
                "heartbeat note must contain 1..={MAX_NOTE_BYTES} non-whitespace bytes"
            )));
        }

        let owner = self.owner_id.clone();
        let run_id = id.to_string();
        let event_id = EventId::new().to_string();
        let payload = serde_json::json!({"note": note}).to_string();
        self.core
            .engine()
            .transaction_with_retry(move || {
                let owner = owner.clone();
                let run_id = run_id.clone();
                let event_id = event_id.clone();
                let payload = payload.clone();
                move |transaction| {
                Box::pin(async move {
                    let run_record = RecordId::new("run", run_id.clone());
                    let mut run_response = transaction
                        .query("SELECT owner_id FROM $run;")
                        .bind(("run", value(run_record.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let runs: Vec<ProgressRunOwner> = run_response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if runs.first().is_none_or(|run| run.owner_id != owner) {
                        return Err(crate::SurrealError::Record("run not found".into()));
                    }

                    let mut heartbeat_response = transaction
                        .query("SELECT created_at FROM run_event WHERE run_id = $run AND owner_id = $owner AND kind = 'agent.heartbeat' ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(run_record.clone())))
                        .bind(("owner", value(owner.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let latest_heartbeats: Vec<HeartbeatCursor> = heartbeat_response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    if let Some(last) = latest_heartbeats
                        .first()
                        .and_then(|event| event.created_at.as_ref())
                    {
                        let last = last.to_string();
                        if chrono::DateTime::parse_from_rfc3339(&last)
                            .ok()
                            .is_some_and(|last| {
                                (chrono::Utc::now() - last.with_timezone(&chrono::Utc))
                                    .num_milliseconds()
                                    < MIN_INTERVAL_MS
                            })
                        {
                            return Ok(false);
                        }
                    }

                    let mut latest_response = transaction
                        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(run_record.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let latest: Vec<ProgressSeq> = latest_response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    let seq = latest.first().map_or(1, |event| event.seq + 1);
                    let record = RunEventRecord {
                        id: RecordId::new("run_event", event_id.clone()),
                        record_id: event_id,
                        owner_id: owner,
                        run_id: run_record,
                        seq,
                        kind: "agent.heartbeat".to_owned(),
                        payload: Some(
                            serde_json::json!({
                                "severity": "info",
                                "message": "Delegated agent heartbeat",
                                "payload": payload,
                            })
                            .to_string(),
                        ),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(record.id.clone())))
                        .bind(("event", value(record)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    Ok(true)
                })
                }
            })
            .await
            .map_err(storage_error)
    }

    async fn create_recipe_run(
        &self,
        id: &str,
        recipe_name: &str,
        thread_id: &str,
        plan: &str,
        max_attempts: i64,
    ) -> Result<()> {
        if id.is_empty() || id.len() > 128 || id != id.trim() {
            return Err(PhoenixError::Invalid(
                "a recipe run identifier must be 1-128 bytes without surrounding whitespace".into(),
            ));
        }
        if recipe_name.trim().is_empty() || recipe_name.len() > 255 {
            return Err(PhoenixError::Invalid(
                "a recipe name must be 1-255 bytes".into(),
            ));
        }
        if max_attempts < 1 {
            return Err(PhoenixError::Invalid(
                "a recipe run needs at least one attempt".into(),
            ));
        }
        self.core
            .get_thread_for_owner(thread_id, &self.owner_id)
            .await
            .map_err(storage_error)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_owned(),
            })?;
        if self.get_recipe_run(id).await?.is_some() {
            return Ok(());
        }
        self.core
            .engine()
            .execute_with(
                "CREATE $id CONTENT { owner_id: $owner, \
                 recipe_name: $recipe_name, thread_id: $thread_id, plan: $plan, \
                 steps: '{}', state: 'created', output: NONE, error: NONE, \
                 max_attempts: $max_attempts, created_at: $created_at, \
                 updated_at: NONE, ended_at: NONE };",
                vec![
                    ("id", value(RecordId::new("recipe_runs", id))),
                    ("owner", value(self.owner_id.clone())),
                    ("recipe_name", value(recipe_name.to_string())),
                    ("thread_id", value(thread_id.to_string())),
                    ("plan", value(plan.to_string())),
                    ("max_attempts", value(max_attempts)),
                    ("created_at", value(chrono::Utc::now().to_rfc3339())),
                ],
            )
            .await
            .map_err(storage_error)
    }

    async fn get_recipe_run(&self, id: &str) -> Result<Option<crate::RecipeRunRow>> {
        let rows: Vec<RecipeRunRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(RecordId::new("recipe_runs", id))),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::recipe_run_row))
    }

    async fn update_recipe_run(
        &self,
        id: &str,
        state: Option<&str>,
        steps: Option<&str>,
        output: Option<&str>,
        error: Option<&str>,
        ended: bool,
    ) -> Result<bool> {
        // Only the fields the caller supplied are written; `None` means "leave
        // the persisted value alone" (the old COALESCE semantics).
        let mut assignments = vec!["updated_at = $updated_at".to_string()];
        let mut params: Vec<(&'static str, surrealdb::types::Value)> = vec![
            ("id", value(RecordId::new("recipe_runs", id))),
            ("owner", value(self.owner_id.clone())),
            ("updated_at", value(chrono::Utc::now().to_rfc3339())),
        ];
        if let Some(state) = state {
            assignments.push("state = $state".to_string());
            params.push(("state", value(state.to_string())));
        }
        if let Some(steps) = steps {
            assignments.push("steps = $steps".to_string());
            params.push(("steps", value(steps.to_string())));
        }
        if let Some(output) = output {
            assignments.push("output = $output".to_string());
            params.push(("output", value(output.to_string())));
        }
        if let Some(error) = error {
            assignments.push("error = $error".to_string());
            params.push(("error", value(error.to_string())));
        }
        if ended {
            assignments.push("ended_at = $ended_at".to_string());
            params.push(("ended_at", value(chrono::Utc::now().to_rfc3339())));
        }
        let statement = format!(
            "UPDATE $id SET {} WHERE owner_id = $owner RETURN AFTER;",
            assignments.join(", ")
        );
        let rows: Vec<RecipeRunRecord> = self
            .core
            .engine()
            .query_with(&statement, params)
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn list_recipe_runs_for_thread(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::RecipeRunRow>> {
        let rows: Vec<RecipeRunRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM recipe_runs WHERE thread_id = $thread AND owner_id = $owner \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("thread", value(thread_id.to_string())),
                    ("owner", value(self.owner_id.clone())),
                    ("limit", value(limit.clamp(1, 10_000) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::recipe_run_row).collect())
    }

    async fn list_resumable_recipe_runs(&self, limit: usize) -> Result<Vec<crate::RecipeRunRow>> {
        // A run left `running` by a stopped process is not finished: it is
        // resumable. Terminal states are `completed`, `failed`, `cancelled`.
        let rows: Vec<RecipeRunRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM recipe_runs WHERE owner_id = $owner \
                 AND state IN ['created', 'running'] \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("limit", value(limit.clamp(1, 10_000) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::recipe_run_row).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SurrealEngine, ThreadRecord, MESSAGE_LIST_FIELDS};

    /// Write a full thread row: the boot schema defines the core `thread` DDL
    /// itself (its mixed DDL+backfill group stays in the boot path), so the
    /// fixture needs no defensive field definitions.
    async fn seed_thread(core: &SurrealCoreStore, owner_id: &str) -> ThreadRecord {
        let id = ThreadId::new();
        let now = Datetime::now();
        let thread = ThreadRecord {
            id: RecordId::new("thread", id.to_string()),
            record_id: id.to_string(),
            owner_id: owner_id.to_string(),
            title: Some("projection thread".to_string()),
            workspace: Some("workspace-a".to_string()),
            mode: "default".to_string(),
            session_name: Some("session-a".to_string()),
            forked_from: Some("origin-thread".to_string()),
            forked_at_message_id: Some("origin-message".to_string()),
            created_at: now,
            updated_at: now,
            history_seq: 0,
        };
        core.create_thread(&thread).await.expect("seed thread");
        thread
    }

    /// Task E5: list reads must not transfer the large run blobs. A run is
    /// seeded with a 1 MiB `input`; every list method decodes the row without
    /// it (the row DTO maps a missing input to the empty string) while the
    /// single-run detail read still returns the full value.
    #[tokio::test]
    async fn list_queries_do_not_fetch_large_blobs() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let core = SurrealCoreStore::new(engine);
        let repository = SurrealRunRepository::new(core.clone(), "owner-a");
        let thread = seed_thread(&core, "owner-a").await;
        let thread_id: ThreadId = thread.record_id.parse().expect("thread id");
        let run_id = RunId::new();
        let input = "x".repeat(1024 * 1024);
        repository
            .create_run_with_parent(run_id, thread_id, &input, None)
            .await
            .expect("seed run");

        let listed = [
            (
                "list_runs",
                repository.list_runs(10).await.expect("list runs"),
            ),
            (
                "list_active_runs",
                repository
                    .list_active_runs()
                    .await
                    .expect("list active runs"),
            ),
            (
                "list_runs_for_thread",
                repository
                    .list_runs_for_thread(thread_id, 10)
                    .await
                    .expect("list thread runs"),
            ),
        ];
        for (method, rows) in listed {
            assert_eq!(rows.len(), 1, "{method} returns the seeded run");
            assert!(
                rows[0].input.is_empty(),
                "{method} must not fetch the 1 MiB run input"
            );
        }

        let detail = repository
            .get_run(run_id)
            .await
            .expect("get run")
            .expect("the seeded run exists");
        assert_eq!(detail.input, input, "single-run detail reads keep SELECT *");
    }

    /// Task E5: thread lists carry only the fields their callers read; the
    /// single-thread detail read keeps `SELECT *`, so the session name and fork
    /// lineage survive there.
    #[tokio::test]
    async fn thread_lists_do_not_fetch_detail_only_fields() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let core = SurrealCoreStore::new(engine);
        let thread = seed_thread(&core, "owner-a").await;

        let listed = core
            .list_threads("owner-a", 10)
            .await
            .expect("list threads");
        assert_eq!(listed.len(), 1, "the seeded thread is listed");
        assert!(
            listed[0].session_name.is_none() && listed[0].forked_from.is_none(),
            "thread lists must not fetch detail-only fields"
        );

        let detail = core
            .get_thread_for_owner(&thread.record_id, "owner-a")
            .await
            .expect("get thread")
            .expect("the seeded thread exists");
        assert_eq!(detail.session_name.as_deref(), Some("session-a"));
        assert_eq!(detail.forked_from.as_deref(), Some("origin-thread"));
    }

    /// Task E5 fix round: `message.search_text` is a schema-computed copy of
    /// `parts` (`VALUE parts`) kept only for the BM25 index. `SELECT *` ships
    /// the message body twice; the list projection must not carry it.
    #[tokio::test]
    async fn message_lists_do_not_fetch_the_search_text_duplicate() {
        #[derive(Debug, surrealdb::types::SurrealValue)]
        struct MessageWithSearchText {
            id: RecordId,
            record_id: String,
            owner_id: String,
            thread_id: RecordId,
            run_id: Option<RecordId>,
            role: String,
            parts: String,
            name: Option<String>,
            tool_call_id: Option<String>,
            tool_calls: Option<String>,
            created_at: Datetime,
            search_text: Option<String>,
        }

        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let core = SurrealCoreStore::new(engine.clone());
        let thread = seed_thread(&core, "owner-a").await;
        let thread_record = RecordId::new("thread", thread.record_id.clone());
        let parts = "{\"text\":\"hello\"}";
        core.append_message(&crate::MessageRecord {
            id: RecordId::new("message", "message-1"),
            record_id: "message-1".to_string(),
            owner_id: "owner-a".to_string(),
            thread_id: thread_record.clone(),
            run_id: None,
            role: "user".to_string(),
            parts: parts.to_string(),
            name: None,
            tool_call_id: None,
            tool_calls: None,
            created_at: Datetime::now(),
        })
        .await
        .expect("seed message");

        let full: Vec<MessageWithSearchText> = engine
            .query_with(
                "SELECT * FROM message WHERE thread_id = $thread;",
                vec![("thread", value(thread_record.clone()))],
            )
            .await
            .expect("read full message rows");
        assert_eq!(
            full[0].search_text.as_deref(),
            Some(parts),
            "fixture: SELECT * carries search_text, the duplicate of parts"
        );

        let projected: Vec<MessageWithSearchText> = engine
            .query_with(
                &format!("SELECT {MESSAGE_LIST_FIELDS} FROM message WHERE thread_id = $thread;"),
                vec![("thread", value(thread_record))],
            )
            .await
            .expect("read projected message rows");
        assert_eq!(projected.len(), 1);
        assert_eq!(
            projected[0].parts, parts,
            "the projection keeps the message body"
        );
        assert!(
            projected[0].search_text.is_none(),
            "message lists must not fetch the search_text duplicate"
        );

        let listed = core
            .list_messages_for_owner(&thread.record_id, "owner-a", 10)
            .await
            .expect("list messages");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].parts, parts);
    }
}
