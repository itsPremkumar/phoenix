use crate::{
    WorkflowApprovalCommit, WorkflowApprovalCommitOutcome, WorkflowPlanApprovalOutcome,
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRepository, WorkflowRow, WorkflowRunEventRow,
    WorkflowRunRow, WorkflowRunUpdate, WorkflowTriggerPage, WorkflowTriggerRow,
    WorkflowWorktreeRow, WORKFLOW_TRIGGER_PAGE_MAX,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use surrealdb::types::SurrealValue;

use crate::{engine::value, CountedTransaction, SurrealEngine, SurrealError, SurrealResult};

/// Bounded retries when an unguarded read-modify-write loses the payload
/// compare-and-set to a concurrent writer. Fenced updates never retry.
const MAX_RUN_UPDATE_ATTEMPTS: u32 = 8;

/// Bounded retries when a plan approval loses the payload compare-and-set to
/// a concurrent writer.
const MAX_PLAN_APPROVE_ATTEMPTS: u32 = 8;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Envelope {
    record_id: String,
    payload: String,
    workflow_id: Option<String>,
    run_id: Option<String>,
    created_at: Option<String>,
    version: Option<i64>,
    seq: Option<i64>,
    name: Option<String>,
    state: Option<String>,
    due_at: Option<String>,
    enabled: Option<bool>,
    node: Option<String>,
    path: Option<String>,
}

#[derive(Default)]
struct EnvelopeMetadata {
    workflow_id: Option<String>,
    run_id: Option<String>,
    created_at: Option<String>,
    version: Option<i64>,
    seq: Option<i64>,
    name: Option<String>,
    state: Option<String>,
    due_at: Option<String>,
    enabled: Option<bool>,
    node: Option<String>,
    path: Option<String>,
}

#[derive(Debug, Clone, SurrealValue)]
struct SeqRecord {
    seq: i64,
}

/// Minimal projection of an optionally-sequenced event column.
#[derive(Debug, Clone, SurrealValue)]
struct SeqOnly {
    seq: Option<i64>,
}

/// Minimal projection of a record id.
#[derive(Debug, Clone, SurrealValue)]
struct IdRecord {
    record_id: String,
}

#[derive(Clone)]
pub struct SurrealWorkflowRepository {
    engine: SurrealEngine,
}

impl SurrealWorkflowRepository {
    const TRIGGER_CURSOR_SEPARATOR: char = '\u{1f}';

    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    fn query_error(error: impl std::fmt::Display) -> crate::SurrealError {
        crate::SurrealError::Query(error.to_string())
    }

    fn trigger_page_cursor(created_at: &str, record_id: &str) -> String {
        format!("{created_at}{}{record_id}", Self::TRIGGER_CURSOR_SEPARATOR)
    }

    fn parse_trigger_page_cursor(raw: &str) -> Result<(String, String)> {
        if raw.len() > 2048 {
            return Err(PhoenixError::Invalid(
                "workflow trigger cursor exceeds the supported length".to_owned(),
            ));
        }
        let (created_at, record_id) = raw
            .split_once(Self::TRIGGER_CURSOR_SEPARATOR)
            .ok_or_else(|| PhoenixError::Invalid("invalid workflow trigger cursor".to_owned()))?;
        if created_at.is_empty() || record_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "invalid workflow trigger cursor".to_owned(),
            ));
        }
        Ok((created_at.to_owned(), record_id.to_owned()))
    }

    fn storage(error: SurrealError) -> PhoenixError {
        let message = error.to_string();
        if error.is_conflict() {
            PhoenixError::Conflict(message)
        } else {
            PhoenixError::Storage(message)
        }
    }

    fn envelope<T: Serialize>(id: &str, row: &T, metadata: EnvelopeMetadata) -> Result<Envelope> {
        let EnvelopeMetadata {
            workflow_id,
            run_id,
            created_at,
            version,
            seq,
            name,
            state,
            due_at,
            enabled,
            node,
            path,
        } = metadata;
        Ok(Envelope {
            record_id: id.to_owned(),
            payload: serde_json::to_string(row)
                .map_err(|e| PhoenixError::Storage(e.to_string()))?,
            workflow_id,
            run_id,
            created_at,
            version,
            seq,
            name,
            state,
            due_at,
            enabled,
            node,
            path,
        })
    }

    async fn create<T: Serialize>(
        &self,
        table: &str,
        id: &str,
        row: &T,
        metadata: EnvelopeMetadata,
    ) -> Result<()> {
        let env = Self::envelope(id, row, metadata)?;
        let _: Vec<Envelope> = self
            .engine
            .query_with(
                "CREATE type::record($table, $id) CONTENT $record RETURN AFTER;",
                vec![
                    ("table", value(table.to_owned())),
                    ("id", value(id.to_owned())),
                    ("record", value(env)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn raw(&self, table: &str, id: &str) -> Result<Option<Envelope>> {
        let rows: Vec<Envelope> = self
            .engine
            .query_with(
                &format!("SELECT * FROM {table} WHERE record_id = $id LIMIT 1;"),
                vec![("id", value(id.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next())
    }

    async fn one<T: DeserializeOwned>(&self, table: &str, id: &str) -> Result<Option<T>> {
        self.raw(table, id)
            .await?
            .map(|r| {
                serde_json::from_str(&r.payload).map_err(|e| PhoenixError::Storage(e.to_string()))
            })
            .transpose()
    }

    async fn list<T: DeserializeOwned>(
        &self,
        table: &str,
        filter: &str,
        params: Vec<(&'static str, surrealdb::types::Value)>,
    ) -> Result<Vec<T>> {
        let rows: Vec<Envelope> = self
            .engine
            .query_with(&format!("SELECT * FROM {table} WHERE {filter};"), params)
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .map(|r| {
                serde_json::from_str(&r.payload).map_err(|e| PhoenixError::Storage(e.to_string()))
            })
            .collect()
    }

    /// One optimistic read-modify-write attempt for a workflow run.
    ///
    /// Reads the stored envelope inside the transaction, applies `mutate`, and
    /// writes it back only while the stored payload is still the one that was
    /// read. `phoenix_workflow_run` has no revision column (its `version`
    /// column carries the plan version), and `updated_at` lives inside the
    /// serialized payload, so the expected token is that payload itself: it
    /// embeds `updated_at`, which every write stamps, together with every other
    /// field, which makes the compare-and-set strictly stronger than one on
    /// `updated_at` alone. A guard miss is a retryable conflict; the caller
    /// re-reads in a fresh transaction.
    async fn update_run_once(
        transaction: &mut CountedTransaction<'_>,
        id: &str,
        mutate: &impl Fn(&mut WorkflowRunRow) -> Result<()>,
    ) -> SurrealResult<bool> {
        let mut response = transaction
            .query("SELECT * FROM phoenix_workflow_run WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(id.to_owned())))
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        let rows: Vec<Envelope> = response
            .take(0)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        let Some(stored) = rows.into_iter().next() else {
            return Ok(false);
        };
        let mut row: WorkflowRunRow = serde_json::from_str(&stored.payload)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        mutate(&mut row).map_err(|error| SurrealError::Record(error.to_string()))?;
        row.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let envelope = Self::envelope(
            id,
            &row,
            EnvelopeMetadata {
                workflow_id: Some(row.workflow_id.clone()),
                created_at: Some(row.created_at.clone()),
                version: Some(row.plan_version),
                state: Some(row.state.clone()),
                ..EnvelopeMetadata::default()
            },
        )
        .map_err(|error| SurrealError::Record(error.to_string()))?;
        let mut response = transaction
            .query(
                "UPDATE phoenix_workflow_run SET payload = $payload, state = $state \
                 WHERE record_id = $id AND payload = $expected RETURN AFTER;",
            )
            .bind(("payload", value(envelope.payload)))
            .bind(("state", value(row.state)))
            .bind(("id", value(id.to_owned())))
            .bind(("expected", value(stored.payload)))
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        let updated: Vec<Envelope> = response
            .take(0)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        if updated.is_empty() {
            return Err(SurrealError::Transaction(format!(
                "workflow run {id} changed while it was being updated"
            )));
        }
        Ok(true)
    }

    /// Run [`Self::update_run_once`] under `transaction_with_retry`, retrying a
    /// compare-and-set miss (a [`SurrealError::Transaction`]) from a fresh
    /// transaction so the retry re-reads the row instead of replaying a stale
    /// one. The attempt bound is the engine's configured conflict budget; an
    /// exhausted budget is a typed [`PhoenixError::Conflict`], matching the
    /// bot patch path, never a generic storage error.
    async fn update_run_guarded<M>(&self, id: &str, mutate: M) -> Result<bool>
    where
        M: Fn(&mut WorkflowRunRow) -> Result<()> + Send + Sync + 'static,
    {
        let id = id.to_owned();
        // The retry factory is `for<'a>`, so its body may borrow captured state
        // for any lifetime: share the merge through an `Arc` instead of a borrow.
        let mutate = std::sync::Arc::new(mutate);
        let attempts = self.engine.connection_tuning().max_conflict_attempts;
        let mut attempt = 1;
        loop {
            let attempt_id = id.clone();
            let mutate = mutate.clone();
            let outcome = self
                .engine
                .transaction_with_retry(move || {
                    let id = attempt_id.clone();
                    let mutate = mutate.clone();
                    move |transaction| {
                        Box::pin(async move {
                            Self::update_run_once(transaction, &id, mutate.as_ref()).await
                        })
                    }
                })
                .await;
            match outcome {
                Ok(updated) => return Ok(updated),
                Err(SurrealError::Transaction(_)) if attempt < attempts => {
                    tokio::time::sleep(std::time::Duration::from_millis(u64::from(attempt) * 10))
                        .await;
                    attempt += 1;
                }
                Err(SurrealError::Transaction(message)) => {
                    return Err(Self::run_update_conflict(&id, attempts, &message));
                }
                Err(error) => return Err(Self::storage(error)),
            }
        }
    }

    /// The typed error for a run update that exhausted its conflict budget.
    fn run_update_conflict(id: &str, attempts: u32, message: &str) -> PhoenixError {
        PhoenixError::Conflict(format!(
            "workflow run `{id}` could not be updated after {attempts} attempt(s): {message}"
        ))
    }
}

#[async_trait]
impl WorkflowRepository for SurrealWorkflowRepository {
    async fn insert_workflow(&self, r: &WorkflowRow) -> Result<()> {
        self.create(
            "phoenix_workflow",
            &r.id,
            r,
            EnvelopeMetadata {
                created_at: Some(r.created_at.clone()),
                name: Some(r.name.clone()),
                state: Some(r.state.clone()),
                ..EnvelopeMetadata::default()
            },
        )
        .await
    }
    async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowRow>> {
        self.one("phoenix_workflow", id).await
    }
    async fn list_workflows(&self, limit: usize) -> Result<Vec<WorkflowRow>> {
        // `record_id` breaks `created_at` ties: callers that grow their read
        // window rely on every larger read being a superset of the smaller one,
        // which an unspecified order among equal timestamps would break.
        self.list(
            "phoenix_workflow",
            "true ORDER BY created_at ASC, record_id ASC LIMIT $limit",
            vec![("limit", value(limit.min(10_000) as i64))],
        )
        .await
    }
    async fn delete_workflow(&self, id: &str) -> Result<bool> {
        let found = self.get_workflow(id).await?.is_some();
        if found {
            self.engine
                .execute_with(
                    "BEGIN TRANSACTION; DELETE phoenix_workflow_event WHERE run_id IN (SELECT VALUE record_id FROM phoenix_workflow_run WHERE workflow_id = $id); DELETE phoenix_workflow_worktree WHERE run_id IN (SELECT VALUE record_id FROM phoenix_workflow_run WHERE workflow_id = $id); DELETE phoenix_workflow_quarantine WHERE workflow_id = $id OR run_id IN (SELECT VALUE record_id FROM phoenix_workflow_run WHERE workflow_id = $id); DELETE phoenix_workflow_trigger WHERE workflow_id = $id; DELETE phoenix_workflow_plan WHERE workflow_id = $id; DELETE phoenix_workflow_run WHERE workflow_id = $id; DELETE phoenix_workflow WHERE record_id = $id; COMMIT TRANSACTION;",
                    vec![("id", value(id.to_owned()))],
                )
                .await
                .map_err(Self::storage)?;
        }
        Ok(found)
    }
    async fn insert_workflow_plan(&self, r: &WorkflowPlanRow) -> Result<()> {
        self.create(
            "phoenix_workflow_plan",
            &r.id,
            r,
            EnvelopeMetadata {
                workflow_id: Some(r.workflow_id.clone()),
                created_at: Some(r.created_at.clone()),
                version: Some(r.version),
                state: Some(r.state.clone()),
                ..EnvelopeMetadata::default()
            },
        )
        .await
    }
    async fn list_workflow_plans(&self, id: &str) -> Result<Vec<WorkflowPlanRow>> {
        let mut rows = self
            .list(
                "phoenix_workflow_plan",
                "workflow_id = $workflow",
                vec![("workflow", value(id.to_owned()))],
            )
            .await?;
        rows.sort_by_key(|row: &WorkflowPlanRow| std::cmp::Reverse(row.version));
        Ok(rows)
    }
    async fn get_workflow_plan(&self, id: &str, version: i64) -> Result<Option<WorkflowPlanRow>> {
        Ok(self
            .list_workflow_plans(id)
            .await?
            .into_iter()
            .find(|p| p.version == version))
    }
    async fn approve_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
        approved_at: &str,
    ) -> Result<WorkflowPlanApprovalOutcome> {
        for _ in 0..MAX_PLAN_APPROVE_ATTEMPTS {
            let rows: Vec<Envelope> = self
                .engine
                .query_with(
                    "SELECT * FROM phoenix_workflow_plan WHERE workflow_id = $workflow AND version = $version LIMIT 1;",
                    vec![
                        ("workflow", value(workflow_id.to_owned())),
                        ("version", value(version)),
                    ],
                )
                .await
                .map_err(Self::storage)?;
            let Some(previous) = rows.into_iter().next() else {
                return Ok(WorkflowPlanApprovalOutcome::NotFound);
            };
            let mut plan: WorkflowPlanRow = serde_json::from_str(&previous.payload)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if plan.state != "draft" {
                return Ok(WorkflowPlanApprovalOutcome::NotDraft { state: plan.state });
            }
            plan.state = "approved".into();
            plan.approved_at = Some(approved_at.to_owned());
            let updated = Self::envelope(
                &plan.id,
                &plan,
                EnvelopeMetadata {
                    workflow_id: Some(plan.workflow_id.clone()),
                    created_at: Some(plan.created_at.clone()),
                    version: Some(plan.version),
                    state: Some(plan.state.clone()),
                    ..EnvelopeMetadata::default()
                },
            )?;
            // Compare-and-set on the whole stored payload: an approval never
            // overwrites content it did not read.
            let written: Vec<Envelope> = self
                .engine
                .query_with(
                    "UPDATE phoenix_workflow_plan SET payload = $payload, state = $state WHERE record_id = $id AND payload = $previous RETURN AFTER;",
                    vec![
                        ("payload", value(updated.payload)),
                        ("state", value(plan.state.clone())),
                        ("id", value(plan.id.clone())),
                        ("previous", value(previous.payload)),
                    ],
                )
                .await
                .map_err(Self::storage)?;
            if !written.is_empty() {
                return Ok(WorkflowPlanApprovalOutcome::Approved(plan));
            }
        }
        Err(PhoenixError::Storage(
            "the workflow plan kept changing while it was being approved".into(),
        ))
    }
    async fn insert_workflow_run(&self, r: &WorkflowRunRow) -> Result<()> {
        self.create(
            "phoenix_workflow_run",
            &r.id,
            r,
            EnvelopeMetadata {
                workflow_id: Some(r.workflow_id.clone()),
                created_at: Some(r.created_at.clone()),
                version: Some(r.plan_version),
                state: Some(r.state.clone()),
                ..EnvelopeMetadata::default()
            },
        )
        .await
    }
    async fn get_workflow_run(&self, id: &str) -> Result<Option<WorkflowRunRow>> {
        self.one("phoenix_workflow_run", id).await
    }
    async fn list_workflow_runs(
        &self,
        id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRow>> {
        self.list(
            "phoenix_workflow_run",
            "($workflow = NONE OR workflow_id = $workflow) ORDER BY created_at DESC, record_id DESC LIMIT $limit",
            vec![
                ("workflow", crate::engine::optional(id.map(str::to_owned))),
                ("limit", value(limit.min(10_000) as i64)),
            ],
        )
        .await
    }
    async fn update_workflow_run(&self, update: WorkflowRunUpdate<'_>) -> Result<bool> {
        let WorkflowRunUpdate {
            id,
            state,
            current_node: node,
            results,
            signals,
            events,
            drift,
            error,
            ended_at,
            expected_updated_at,
        } = update;
        for _ in 0..MAX_RUN_UPDATE_ATTEMPTS {
            let Some(envelope) = self.raw("phoenix_workflow_run", id).await? else {
                return Ok(false);
            };
            let previous_payload = envelope.payload;
            let mut r: WorkflowRunRow = serde_json::from_str(&previous_payload)
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            if expected_updated_at.is_some_and(|expected| r.revision() != expected) {
                return Ok(false);
            }
            if let Some(v) = state {
                r.state = v.into()
            }
            if let Some(v) = node {
                r.current_node = Some(v.into())
            }
            if let Some(v) = results {
                r.results = v.into()
            }
            if let Some(v) = signals {
                r.signals = v.into()
            }
            if let Some(v) = events {
                r.events = v.into()
            }
            if let Some(v) = drift {
                r.drift = v.into()
            }
            if let Some(v) = error {
                r.error = v.map(str::to_owned)
            }
            if let Some(v) = ended_at {
                r.ended_at = v.map(str::to_owned)
            }
            r.updated_at = Some(chrono::Utc::now().to_rfc3339());
            let wf = r.workflow_id.clone();
            let created = r.created_at.clone();
            let version = r.plan_version;
            let env = Self::envelope(
                id,
                &r,
                EnvelopeMetadata {
                    workflow_id: Some(wf),
                    created_at: Some(created),
                    version: Some(version),
                    state: Some(r.state.clone()),
                    ..EnvelopeMetadata::default()
                },
            )?;
            // Compare-and-set on the whole stored payload: only the writer
            // that read this exact row may replace it, so a stale copy can
            // never overwrite a newer state.
            let rows: Vec<Envelope> = self.engine.query_with(
                "UPDATE phoenix_workflow_run SET payload = $payload, state = $state WHERE record_id = $id AND payload = $previous RETURN AFTER;",
                vec![
                    ("payload", value(env.payload)),
                    ("state", value(r.state.clone())),
                    ("id", value(id.to_owned())),
                    ("previous", value(previous_payload)),
                ],
            ).await.map_err(Self::storage)?;
            if !rows.is_empty() {
                return Ok(true);
            }
            if expected_updated_at.is_some() {
                // A fenced writer must never retry onto a newer revision: its
                // authority over the run is gone.
                return Ok(false);
            }
        }
        Err(PhoenixError::Storage(
            "the workflow run kept changing while it was being updated".into(),
        ))
    }
    async fn commit_workflow_approval(
        &self,
        commit: WorkflowApprovalCommit<'_>,
    ) -> Result<WorkflowApprovalCommitOutcome> {
        let WorkflowApprovalCommit {
            run_id,
            expected_run_revision,
            expected_state,
            node,
            awaiting_seq,
            waiting_kind,
            event,
            update,
        } = commit;
        let event_envelope = Self::envelope(
            &event.id,
            &event,
            EnvelopeMetadata {
                run_id: Some(event.run_id.clone()),
                created_at: Some(event.created_at.clone()),
                ..EnvelopeMetadata::default()
            },
        )?;
        let input = ApprovalCommitInput {
            run_id: run_id.to_owned(),
            expected_run_revision: expected_run_revision.to_owned(),
            expected_state: expected_state.to_owned(),
            node: node.to_owned(),
            awaiting_seq,
            waiting_kind: waiting_kind.to_owned(),
            event_id: event.id,
            event_node: event.node,
            event_created_at: event.created_at,
            event_payload: event_envelope.payload,
            update_state: update.state.map(str::to_owned),
            update_node: update.current_node.map(str::to_owned),
            update_results: update.results.map(str::to_owned),
            update_signals: update.signals.map(str::to_owned),
            update_events: update.events.map(str::to_owned),
            update_drift: update.drift.map(str::to_owned),
            update_error: update.error.map(|error| error.map(str::to_owned)),
            update_ended_at: update.ended_at.map(|ended| ended.map(str::to_owned)),
        };
        self.engine
            .transaction_with_retry(move || {
                let input = input.clone();
                move |transaction| {
                    let input = input.clone();
                    Box::pin(async move {
                        let (mut run, previous_payload) =
                            match guard_approval_run(transaction, &input).await? {
                                ApprovalGuard::Proceed {
                                    run,
                                    previous_payload,
                                } => (*run, previous_payload),
                                ApprovalGuard::Refused(outcome) => return Ok(outcome),
                            };
                        if let Some(outcome) =
                            check_approval_waiting_step(transaction, &input).await?
                        {
                            return Ok(outcome);
                        }
                        apply_approval_commit(transaction, &input, &mut run, previous_payload).await
                    })
                }
            })
            .await
            .map_err(Self::storage)
    }
    async fn bind_run_project(&self, id: &str, project_id: &str) -> Result<bool> {
        let project_id = project_id.to_owned();
        self.update_run_guarded(id, move |r| {
            r.project_id = Some(project_id.clone());
            Ok(())
        })
        .await
    }
    async fn append_workflow_run_event(&self, e: &WorkflowRunEventRow) -> Result<i64> {
        let env = Self::envelope(
            &e.id,
            e,
            EnvelopeMetadata {
                run_id: Some(e.run_id.clone()),
                created_at: Some(e.created_at.clone()),
                ..EnvelopeMetadata::default()
            },
        )?;
        // The sequence is allocated by reading the run's last event, so two
        // concurrent appends compute the same next value and one loses the
        // unique `(run_id, seq)` index. The transaction API retries that write
        // conflict, and the retry re-reads the sequence instead of replaying
        // the stale one.
        let seq = self
            .engine
            .transaction_with_retry(move || {
                let id = e.id.clone();
                let payload = env.payload.clone();
                let run = e.run_id.clone();
                let created = e.created_at.clone();
                let node = e.node.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query(
                                "LET $previous = (SELECT VALUE seq FROM phoenix_workflow_event \
                                 WHERE run_id = $run ORDER BY seq DESC LIMIT 1)[0] ?? 0; \
                                 LET $next = $previous + 1; \
                                 CREATE type::record('phoenix_workflow_event', $id) CONTENT { \
                                 record_id: $id, payload: $payload, workflow_id: NONE, \
                                 run_id: $run, created_at: $created, version: NONE, seq: $next, \
                                 name: NONE, state: NONE, due_at: NONE, enabled: NONE, \
                                 node: $node, path: NONE }; \
                                 RETURN { seq: $next };",
                            )
                            .bind(("id", value(id)))
                            .bind(("payload", value(payload)))
                            .bind(("run", value(run)))
                            .bind(("created", value(created)))
                            .bind(("node", crate::engine::optional(node)))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        let rows: Vec<SeqRecord> = response
                            .take(3)
                            .map_err(|error| SurrealError::Record(error.to_string()))?;
                        rows.first().map(|row| row.seq).ok_or_else(|| {
                            SurrealError::Record(
                                "workflow event sequence allocation returned no row".into(),
                            )
                        })
                    })
                }
            })
            .await
            .map_err(Self::storage)?;
        Ok(seq)
    }
    async fn list_workflow_run_events(
        &self,
        id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunEventRow>> {
        // The payload keeps the caller's original row, whose `seq` is the
        // unallocated placeholder; the record's column carries the sequence
        // assigned by `append_workflow_run_event`, so it is authoritative.
        #[derive(surrealdb::types::SurrealValue)]
        struct StoredEvent {
            payload: String,
            seq: i64,
        }
        let rows: Vec<StoredEvent> = self
            .engine
            .query_with(
                "SELECT payload, seq FROM phoenix_workflow_event WHERE run_id = $run ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("run", value(id.to_owned())),
                    ("limit", value(limit.min(10_000) as i64)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .map(|row| {
                let mut event: WorkflowRunEventRow = serde_json::from_str(&row.payload)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                event.seq = row.seq;
                Ok(event)
            })
            .collect()
    }
    async fn insert_workflow_trigger(&self, r: &WorkflowTriggerRow) -> Result<()> {
        self.create(
            "phoenix_workflow_trigger",
            &r.id,
            r,
            EnvelopeMetadata {
                workflow_id: Some(r.workflow_id.clone()),
                created_at: Some(r.created_at.clone()),
                state: Some(r.state.clone()),
                due_at: r.due_at.clone(),
                enabled: Some(r.enabled),
                ..EnvelopeMetadata::default()
            },
        )
        .await
    }
    async fn list_workflow_triggers(&self, id: Option<&str>) -> Result<Vec<WorkflowTriggerRow>> {
        let mut triggers = Vec::new();
        let mut cursor = None;
        let workflow_ids = id.map(|workflow_id| vec![workflow_id.to_owned()]);
        loop {
            let page = self
                .list_workflow_triggers_page(
                    workflow_ids.as_deref(),
                    cursor.as_deref(),
                    WORKFLOW_TRIGGER_PAGE_MAX,
                )
                .await?;
            triggers.extend(page.triggers);
            let Some(next_cursor) = page.next_cursor else {
                return Ok(triggers);
            };
            if cursor.as_deref() == Some(next_cursor.as_str()) {
                return Err(PhoenixError::Storage(
                    "workflow trigger pagination returned a repeated cursor".to_owned(),
                ));
            }
            cursor = Some(next_cursor);
        }
    }

    async fn list_workflow_triggers_page(
        &self,
        workflow_ids: Option<&[String]>,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<WorkflowTriggerPage> {
        let limit = limit.clamp(1, WORKFLOW_TRIGGER_PAGE_MAX);
        let fetch = i64::try_from(limit.saturating_add(1)).map_err(|_| {
            PhoenixError::Invalid("workflow trigger page limit is too large".to_owned())
        })?;
        let mut filters = Vec::new();
        let mut bindings = vec![("limit", value(fetch))];
        if let Some(workflow_ids) = workflow_ids {
            filters.push("workflow_id IN $workflows");
            bindings.push(("workflows", value(workflow_ids.to_vec())));
        }
        if let Some(cursor) = cursor {
            let (created_at, record_id) = Self::parse_trigger_page_cursor(cursor)?;
            filters.push(
                "(created_at > $cursor_created OR \
                 (created_at = $cursor_created AND record_id > $cursor_id))",
            );
            bindings.push(("cursor_created", value(created_at)));
            bindings.push(("cursor_id", value(record_id)));
        }
        let where_clause = if filters.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", filters.join(" AND "))
        };
        let statement = format!(
            "SELECT * FROM phoenix_workflow_trigger{where_clause} \
             ORDER BY created_at ASC, record_id ASC LIMIT $limit;"
        );
        let mut records: Vec<Envelope> = self
            .engine
            .query_with(&statement, bindings)
            .await
            .map_err(Self::storage)?;
        let next_cursor = if records.len() > limit {
            records.truncate(limit);
            let last = records.last().ok_or_else(|| {
                PhoenixError::Storage(
                    "workflow trigger page lost its cursor row after truncation".to_owned(),
                )
            })?;
            let created_at = last.created_at.as_deref().ok_or_else(|| {
                PhoenixError::Storage(format!(
                    "workflow trigger `{}` is missing its ordering timestamp",
                    last.record_id
                ))
            })?;
            Some(Self::trigger_page_cursor(created_at, &last.record_id))
        } else {
            None
        };
        let triggers = records
            .into_iter()
            .map(|record| {
                serde_json::from_str(&record.payload)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .collect::<Result<Vec<WorkflowTriggerRow>>>()?;
        Ok(WorkflowTriggerPage {
            triggers,
            next_cursor,
        })
    }
    async fn get_workflow_trigger(&self, id: &str) -> Result<Option<WorkflowTriggerRow>> {
        self.one("phoenix_workflow_trigger", id).await
    }
    async fn set_workflow_trigger_state(&self, id: &str, state: &str) -> Result<bool> {
        let Some(mut r) = self.get_workflow_trigger(id).await? else {
            return Ok(false);
        };
        r.state = state.into();
        let wf = r.workflow_id.clone();
        let created = r.created_at.clone();
        let due = r.due_at.clone();
        let enabled = r.enabled;
        let env = Self::envelope(
            id,
            &r,
            EnvelopeMetadata {
                workflow_id: Some(wf),
                created_at: Some(created),
                state: Some(state.into()),
                due_at: due,
                enabled: Some(enabled),
                ..EnvelopeMetadata::default()
            },
        )?;
        let rows:Vec<Envelope>=self.engine.query_with("UPDATE phoenix_workflow_trigger SET payload=$payload,state=$state WHERE record_id=$id RETURN AFTER;",vec![("payload",value(env.payload)),("state",value(state.to_owned())),("id",value(id.to_owned()))]).await.map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
    async fn mark_workflow_trigger_fired(&self, id: &str, due: Option<&str>) -> Result<bool> {
        let Some(mut r) = self.get_workflow_trigger(id).await? else {
            return Ok(false);
        };
        r.last_fired_at = Some(chrono::Utc::now().to_rfc3339());
        r.due_at = due.map(str::to_owned);
        let wf = r.workflow_id.clone();
        let created = r.created_at.clone();
        let state = r.state.clone();
        let enabled = r.enabled;
        let env = Self::envelope(
            id,
            &r,
            EnvelopeMetadata {
                workflow_id: Some(wf),
                created_at: Some(created),
                state: Some(state),
                due_at: r.due_at.clone(),
                enabled: Some(enabled),
                ..EnvelopeMetadata::default()
            },
        )?;
        let rows:Vec<Envelope>=self.engine.query_with("UPDATE phoenix_workflow_trigger SET payload=$payload,due_at=$due WHERE record_id=$id RETURN AFTER;",vec![("payload",value(env.payload)),("due",crate::engine::optional(r.due_at)),("id",value(id.to_owned()))]).await.map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
    async fn admit_trigger_occurrence(
        &self,
        trigger_id: &str,
        run: &WorkflowRunRow,
    ) -> Result<bool> {
        let trigger_id = trigger_id.to_owned();
        let run_id = run.id.clone();
        let fired_at = chrono::Utc::now().to_rfc3339();
        let run_envelope = Self::envelope(
            &run.id,
            run,
            EnvelopeMetadata {
                workflow_id: Some(run.workflow_id.clone()),
                created_at: Some(run.created_at.clone()),
                version: Some(run.plan_version),
                state: Some(run.state.clone()),
                ..EnvelopeMetadata::default()
            },
        )?;
        self.engine
            .transaction_with_retry(move || {
                let trigger_id = trigger_id.clone();
                let run_id = run_id.clone();
                let fired_at = fired_at.clone();
                let run_envelope = run_envelope.clone();
                move |transaction| {
                    Box::pin(async move {
                        // Read the trigger inside the transaction so the guard
                        // and the writes below cannot be split by a concurrent
                        // fire, disarm or delete.
                        let mut response = transaction
                            .query(
                                "SELECT * FROM phoenix_workflow_trigger \
                                 WHERE record_id = $id LIMIT 1;",
                            )
                            .bind(("id", value(trigger_id.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let triggers: Vec<Envelope> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let Some(mut trigger) = triggers.into_iter().next() else {
                            return Ok(false);
                        };
                        if trigger.enabled != Some(true)
                            || trigger.state.as_deref() != Some("armed")
                        {
                            return Ok(false);
                        }
                        let mut row: WorkflowTriggerRow = serde_json::from_str(&trigger.payload)
                            .map_err(|error| {
                                crate::SurrealError::Record(format!(
                                    "cannot decode the workflow trigger: {error}"
                                ))
                            })?;
                        row.last_fired_at = Some(fired_at);
                        row.due_at = None;
                        row.state = "fired".into();
                        trigger.payload = serde_json::to_string(&row).map_err(|error| {
                            crate::SurrealError::Record(format!(
                                "cannot encode the workflow trigger: {error}"
                            ))
                        })?;
                        let mut response = transaction
                            .query(
                                "CREATE type::record('phoenix_workflow_run', $id) \
                                 CONTENT $record RETURN AFTER;",
                            )
                            .bind(("id", value(run_id)))
                            .bind(("record", value(run_envelope)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let created: Vec<Envelope> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        if created.is_empty() {
                            return Err(crate::SurrealError::Record(
                                "the trigger occurrence run was not created".into(),
                            ));
                        }
                        let mut response = transaction
                            .query(
                                "UPDATE phoenix_workflow_trigger SET payload = $payload, \
                                 state = 'fired', due_at = NONE WHERE record_id = $id \
                                 RETURN AFTER;",
                            )
                            .bind(("payload", value(trigger.payload)))
                            .bind(("id", value(trigger_id)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let updated: Vec<Envelope> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(!updated.is_empty())
                    })
                }
            })
            .await
            .map_err(Self::storage)
    }
    async fn delete_workflow_trigger(&self, id: &str) -> Result<bool> {
        let found = self.get_workflow_trigger(id).await?.is_some();
        if found {
            self.engine
                .execute_with(
                    "DELETE phoenix_workflow_trigger WHERE record_id=$id;",
                    vec![("id", value(id.to_owned()))],
                )
                .await
                .map_err(Self::storage)?;
        }
        Ok(found)
    }
    async fn insert_workflow_quarantine(&self, r: &WorkflowQuarantineRow) -> Result<()> {
        self.create(
            "phoenix_workflow_quarantine",
            &r.id,
            r,
            EnvelopeMetadata {
                workflow_id: r.workflow_id.clone(),
                run_id: r.run_id.clone(),
                created_at: Some(r.created_at.clone()),
                state: Some(r.state.clone()),
                ..EnvelopeMetadata::default()
            },
        )
        .await
    }
    async fn list_workflow_quarantine(&self, limit: usize) -> Result<Vec<WorkflowQuarantineRow>> {
        self.list(
            "phoenix_workflow_quarantine",
            "true ORDER BY created_at DESC LIMIT $limit",
            vec![("limit", value(limit.min(10_000) as i64))],
        )
        .await
    }
    async fn get_workflow_quarantine(&self, id: &str) -> Result<Option<WorkflowQuarantineRow>> {
        self.one("phoenix_workflow_quarantine", id).await
    }
    async fn resolve_workflow_quarantine(&self, id: &str, state: &str) -> Result<bool> {
        if !matches!(state, "discarded" | "replayed") {
            return Err(PhoenixError::Invalid(format!(
                "unsupported workflow quarantine resolution `{state}`"
            )));
        }
        let Some(stored) = self.raw("phoenix_workflow_quarantine", id).await? else {
            return Ok(false);
        };
        let mut r: WorkflowQuarantineRow = serde_json::from_str(&stored.payload)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        if r.state != "open" {
            return Ok(false);
        }
        r.state = state.into();
        r.resolved_at = Some(chrono::Utc::now().to_rfc3339());
        let env = Self::envelope(
            id,
            &r,
            EnvelopeMetadata {
                workflow_id: r.workflow_id.clone(),
                run_id: r.run_id.clone(),
                created_at: Some(r.created_at.clone()),
                state: Some(state.into()),
                ..EnvelopeMetadata::default()
            },
        )?;
        let rows: Vec<Envelope> = self
            .engine
            .query_with(
                "UPDATE phoenix_workflow_quarantine SET payload = $payload, state = $state \
                 WHERE record_id = $id AND state = 'open' AND payload = $expected RETURN AFTER;",
                vec![
                    ("payload", value(env.payload)),
                    ("state", value(state.to_owned())),
                    ("id", value(id.to_owned())),
                    ("expected", value(stored.payload)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
    async fn insert_workflow_worktree(&self, r: &WorkflowWorktreeRow) -> Result<()> {
        self.create(
            "phoenix_workflow_worktree",
            &r.id,
            r,
            EnvelopeMetadata {
                run_id: Some(r.run_id.clone()),
                created_at: Some(r.created_at.clone()),
                state: Some(r.state.clone()),
                node: Some(r.node.clone()),
                path: Some(r.path.clone()),
                ..EnvelopeMetadata::default()
            },
        )
        .await
    }
    async fn list_workflow_worktrees(&self, id: &str) -> Result<Vec<WorkflowWorktreeRow>> {
        self.list(
            "phoenix_workflow_worktree",
            "run_id = $run ORDER BY created_at ASC",
            vec![("run", value(id.to_owned()))],
        )
        .await
    }
    async fn release_workflow_worktree(&self, id: &str, node: &str) -> Result<bool> {
        let rows = self.list_workflow_worktrees(id).await?;
        let Some(mut r) = rows
            .into_iter()
            .find(|w| w.node == node && w.state == "held")
        else {
            return Ok(false);
        };
        r.state = "released".into();
        r.released_at = Some(chrono::Utc::now().to_rfc3339());
        let env = Self::envelope(
            &r.id,
            &r,
            EnvelopeMetadata {
                run_id: Some(r.run_id.clone()),
                created_at: Some(r.created_at.clone()),
                state: Some(r.state.clone()),
                node: Some(r.node.clone()),
                path: Some(r.path.clone()),
                ..EnvelopeMetadata::default()
            },
        )?;
        let updated:Vec<Envelope>=self.engine.query_with("UPDATE phoenix_workflow_worktree SET payload=$payload,state='released' WHERE record_id=$id AND state='held' RETURN AFTER;",vec![("payload",value(env.payload)),("id",value(r.id))]).await.map_err(Self::storage)?;
        Ok(!updated.is_empty())
    }
}

/// Owned form of one approval commit: the transaction factory clones it per
/// attempt, so it carries no borrows.
#[derive(Clone)]
struct ApprovalCommitInput {
    run_id: String,
    expected_run_revision: String,
    expected_state: String,
    node: String,
    awaiting_seq: i64,
    waiting_kind: String,
    event_id: String,
    event_node: Option<String>,
    event_created_at: String,
    event_payload: String,
    update_state: Option<String>,
    update_node: Option<String>,
    update_results: Option<String>,
    update_signals: Option<String>,
    update_events: Option<String>,
    update_drift: Option<String>,
    update_error: Option<Option<String>>,
    update_ended_at: Option<Option<String>>,
}

/// The run an approval commit guards, or the outcome that refused it.
enum ApprovalGuard {
    Proceed {
        // Boxed: the run row is far larger than the refusal outcome.
        run: Box<WorkflowRunRow>,
        previous_payload: String,
    },
    Refused(WorkflowApprovalCommitOutcome),
}

/// Re-read the run inside the transaction: the guards and the writes of one
/// approval cannot be split by a cancel, a re-park or a second decision.
async fn guard_approval_run(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    input: &ApprovalCommitInput,
) -> crate::SurrealResult<ApprovalGuard> {
    let query_error = SurrealWorkflowRepository::query_error;
    let mut response = transaction
        .query("SELECT * FROM phoenix_workflow_run WHERE record_id = $id LIMIT 1;")
        .bind(("id", value(input.run_id.clone())))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let runs: Vec<Envelope> = response.take(0).map_err(query_error)?;
    let Some(envelope) = runs.into_iter().next() else {
        return Ok(ApprovalGuard::Refused(
            WorkflowApprovalCommitOutcome::RunNotFound,
        ));
    };
    let previous_payload = envelope.payload;
    let run: WorkflowRunRow = serde_json::from_str(&previous_payload).map_err(|error| {
        crate::SurrealError::Record(format!("cannot decode the workflow run: {error}"))
    })?;
    if run.revision() != input.expected_run_revision.as_str() {
        return Ok(ApprovalGuard::Refused(
            WorkflowApprovalCommitOutcome::StaleRevision,
        ));
    }
    if run.state != input.expected_state || run.current_node.as_deref() != Some(input.node.as_str())
    {
        return Ok(ApprovalGuard::Refused(
            WorkflowApprovalCommitOutcome::NotWaiting,
        ));
    }
    Ok(ApprovalGuard::Proceed {
        run: Box::new(run),
        previous_payload,
    })
}

/// Verify the waiting step the decision binds to is still current, and that
/// no decision exists for it yet. `None` means the commit may proceed.
async fn check_approval_waiting_step(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    input: &ApprovalCommitInput,
) -> crate::SurrealResult<Option<WorkflowApprovalCommitOutcome>> {
    let query_error = SurrealWorkflowRepository::query_error;
    let mut response = transaction
        .query(
            "SELECT * FROM phoenix_workflow_event \
             WHERE run_id = $run AND seq = $seq LIMIT 1;",
        )
        .bind(("run", value(input.run_id.clone())))
        .bind(("seq", value(input.awaiting_seq)))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let waiting: Vec<Envelope> = response.take(0).map_err(query_error)?;
    let Some(waiting) = waiting.into_iter().next() else {
        return Ok(Some(WorkflowApprovalCommitOutcome::WaitingStepChanged));
    };
    let waiting_event: WorkflowRunEventRow =
        serde_json::from_str(&waiting.payload).map_err(|error| {
            crate::SurrealError::Record(format!("cannot decode the waiting event: {error}"))
        })?;
    if waiting_event.kind != input.waiting_kind {
        return Ok(Some(WorkflowApprovalCommitOutcome::WaitingStepChanged));
    }
    // One decision per waiting step: the deterministic event id is the guard.
    let mut response = transaction
        .query("SELECT record_id FROM phoenix_workflow_event WHERE record_id = $id LIMIT 1;")
        .bind(("id", value(input.event_id.clone())))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let decided: Vec<IdRecord> = response.take(0).map_err(query_error)?;
    if decided.is_empty() {
        Ok(None)
    } else {
        Ok(Some(WorkflowApprovalCommitOutcome::AlreadyDecided))
    }
}

/// Apply the decision to the run and append its event in the same
/// transaction, allocating the next run sequence inside it.
async fn apply_approval_commit(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    input: &ApprovalCommitInput,
    run: &mut WorkflowRunRow,
    previous_payload: String,
) -> crate::SurrealResult<WorkflowApprovalCommitOutcome> {
    let query_error = SurrealWorkflowRepository::query_error;
    let mut response = transaction
        .query(
            "SELECT seq FROM phoenix_workflow_event \
             WHERE run_id = $run ORDER BY seq DESC LIMIT 1;",
        )
        .bind(("run", value(input.run_id.clone())))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let previous: Vec<SeqOnly> = response.take(0).map_err(query_error)?;
    let next_seq = previous.first().and_then(|record| record.seq).unwrap_or(0) + 1;
    if let Some(state) = &input.update_state {
        run.state = state.clone();
    }
    if let Some(node) = &input.update_node {
        run.current_node = Some(node.clone());
    }
    if let Some(results) = &input.update_results {
        run.results = results.clone();
    }
    if let Some(signals) = &input.update_signals {
        run.signals = signals.clone();
    }
    if let Some(events) = &input.update_events {
        run.events = events.clone();
    }
    if let Some(drift) = &input.update_drift {
        run.drift = drift.clone();
    }
    if let Some(error) = &input.update_error {
        run.error = error.clone();
    }
    if let Some(ended_at) = &input.update_ended_at {
        run.ended_at = ended_at.clone();
    }
    run.updated_at = Some(chrono::Utc::now().to_rfc3339());
    let workflow = run.workflow_id.clone();
    let created = run.created_at.clone();
    let version = run.plan_version;
    let state_column = run.state.clone();
    let run_envelope = SurrealWorkflowRepository::envelope(
        &input.run_id,
        run,
        EnvelopeMetadata {
            workflow_id: Some(workflow),
            created_at: Some(created),
            version: Some(version),
            state: Some(state_column.clone()),
            ..EnvelopeMetadata::default()
        },
    )
    .map_err(|error| crate::SurrealError::Record(error.to_string()))?;
    let mut response = transaction
        .query(
            "UPDATE phoenix_workflow_run SET payload = $payload, state = $state \
             WHERE record_id = $id AND payload = $previous RETURN AFTER;",
        )
        .bind(("payload", value(run_envelope.payload)))
        .bind(("state", value(state_column)))
        .bind(("id", value(input.run_id.clone())))
        .bind(("previous", value(previous_payload)))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let updated: Vec<Envelope> = response.take(0).map_err(query_error)?;
    if updated.is_empty() {
        return Ok(WorkflowApprovalCommitOutcome::StaleRevision);
    }
    let mut response = transaction
        .query(
            "CREATE type::record('phoenix_workflow_event', $id) CONTENT { \
             record_id: $id, payload: $payload, workflow_id: NONE, run_id: $run, \
             created_at: $created, version: NONE, seq: $next, name: NONE, state: NONE, \
             due_at: NONE, enabled: NONE, node: $node, path: NONE };",
        )
        .bind(("id", value(input.event_id.clone())))
        .bind(("payload", value(input.event_payload.clone())))
        .bind(("run", value(input.run_id.clone())))
        .bind(("created", value(input.event_created_at.clone())))
        .bind(("next", value(next_seq)))
        .bind(("node", crate::engine::optional(input.event_node.clone())))
        .await
        .map_err(query_error)?
        .check()
        .map_err(query_error)?;
    let created_events: Vec<Envelope> = response.take(0).map_err(query_error)?;
    if created_events.is_empty() {
        return Err(crate::SurrealError::Record(
            "the approval decision event was not created".into(),
        ));
    }
    Ok(WorkflowApprovalCommitOutcome::Applied { seq: next_seq })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_storage_errors_preserve_unique_conflicts_without_misnaming_them() {
        let error = SurrealWorkflowRepository::storage(SurrealError::Query(
            "Database index `phoenix_workflow_plan_version` already contains 2, with record `plan:1`"
                .into(),
        ));

        assert!(matches!(&error, PhoenixError::Conflict(_)));
        assert!(!error.to_string().contains("workflow with that name"));
    }

    #[test]
    fn workflow_storage_errors_keep_non_conflicts_as_storage_errors() {
        let error = SurrealWorkflowRepository::storage(SurrealError::Query(
            "syntax error: unexpected token".into(),
        ));

        assert!(matches!(&error, PhoenixError::Storage(_)));
    }

    #[test]
    fn workflow_trigger_cursors_reject_malformed_or_oversized_values() {
        assert!(SurrealWorkflowRepository::parse_trigger_page_cursor("missing-separator").is_err());
        assert!(SurrealWorkflowRepository::parse_trigger_page_cursor("\u{1f}record").is_err());
        assert!(SurrealWorkflowRepository::parse_trigger_page_cursor("time\u{1f}").is_err());
        assert!(SurrealWorkflowRepository::parse_trigger_page_cursor(&"x".repeat(2049)).is_err());
    }

    #[tokio::test]
    async fn workflow_trigger_pages_are_bounded_complete_and_owner_filtered(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let engine = SurrealEngine::open_isolated().await?;
        let repository = SurrealWorkflowRepository::new(engine);
        for index in 0..205 {
            let trigger = WorkflowTriggerRow {
                id: format!("trigger-{index:03}"),
                workflow_id: if index % 2 == 0 {
                    "workflow-a".to_owned()
                } else {
                    "workflow-b".to_owned()
                },
                kind: "manual".to_owned(),
                pattern: "".to_owned(),
                enabled: true,
                due_at: None,
                last_fired_at: None,
                state: "armed".to_owned(),
                payload: "{}".to_owned(),
                created_at: "2026-12-24T00:00:00Z".to_owned(),
            };
            repository.insert_workflow_trigger(&trigger).await?;
        }

        let no_workflows = Vec::new();
        let empty_page = repository
            .list_workflow_triggers_page(Some(no_workflows.as_slice()), None, 17)
            .await?;
        assert!(empty_page.triggers.is_empty());
        assert!(empty_page.next_cursor.is_none());

        let mut seen = Vec::new();
        let mut cursor = None;
        let mut page_count = 0;
        let workflow_ids = vec!["workflow-a".to_owned()];
        loop {
            let page = repository
                .list_workflow_triggers_page(Some(workflow_ids.as_slice()), cursor.as_deref(), 17)
                .await?;
            assert!(page.triggers.len() <= 17);
            assert!(page
                .triggers
                .iter()
                .all(|trigger| trigger.workflow_id == "workflow-a"));
            seen.extend(page.triggers.into_iter().map(|trigger| trigger.id));
            page_count += 1;
            let Some(next_cursor) = page.next_cursor else {
                break;
            };
            assert_ne!(cursor.as_deref(), Some(next_cursor.as_str()));
            cursor = Some(next_cursor);
        }

        assert_eq!(page_count, 7, "103 rows at 17 per page require seven pages");
        assert_eq!(seen.len(), 103);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 103, "the cursor must not repeat a trigger");
        let compatibility_list = repository
            .list_workflow_triggers(Some("workflow-a"))
            .await?;
        assert_eq!(compatibility_list.len(), 103);
        Ok(())
    }

    /// An exhausted conflict budget surfaces as a typed conflict, not as a
    /// generic storage error (the F3 bot patch returns the same variant).
    #[test]
    fn an_exhausted_run_update_is_a_typed_conflict() {
        let error = SurrealWorkflowRepository::run_update_conflict("run-1", 3, "write conflict");
        assert!(matches!(error, PhoenixError::Conflict(_)), "{error:?}");
    }

    fn run_row(id: &str) -> WorkflowRunRow {
        WorkflowRunRow {
            id: id.to_owned(),
            workflow_id: "workflow-1".to_owned(),
            plan_version: 1,
            project_id: None,
            state: "running".to_owned(),
            current_node: None,
            results: "[]".to_owned(),
            signals: "[]".to_owned(),
            events: "[]".to_owned(),
            drift: "[]".to_owned(),
            error: None,
            created_at: "2026-12-12T00:00:00Z".to_owned(),
            updated_at: None,
            started_at: None,
            ended_at: None,
        }
    }

    /// Two tasks update different fields of the same run at the same time.
    /// The guarded update must retry the loser against the fresh row instead
    /// of writing its stale copy back over the winner's field.
    #[tokio::test]
    async fn concurrent_run_updates_never_lose_a_field() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealWorkflowRepository::new(engine);
        let run = run_row("run-race");
        repository.insert_workflow_run(&run).await.unwrap();
        let first = repository.clone();
        let second = repository.clone();
        let (results, signals) = tokio::join!(
            first.update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                results: Some("[\"first\"]"),
                ..WorkflowRunUpdate::default()
            }),
            second.update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                signals: Some("[\"second\"]"),
                ..WorkflowRunUpdate::default()
            })
        );
        assert!(results.unwrap());
        assert!(signals.unwrap());
        let stored = repository.get_workflow_run(&run.id).await.unwrap().unwrap();
        assert_eq!(stored.results, "[\"first\"]");
        assert_eq!(stored.signals, "[\"second\"]");
    }

    /// A fenced writer that read revision R must not apply after another
    /// writer moved the run to R+1: the late write is rejected, not merged.
    #[tokio::test]
    async fn a_fenced_update_after_a_newer_write_is_rejected() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealWorkflowRepository::new(engine);
        let run = run_row("run-fenced");
        repository.insert_workflow_run(&run).await.unwrap();
        let revision = repository
            .get_workflow_run(&run.id)
            .await
            .unwrap()
            .unwrap()
            .revision()
            .to_string();

        assert!(repository
            .update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                state: Some("cancelled"),
                expected_updated_at: Some(&revision),
                ..WorkflowRunUpdate::default()
            })
            .await
            .unwrap());

        assert!(!repository
            .update_workflow_run(WorkflowRunUpdate {
                id: &run.id,
                state: Some("running"),
                results: Some("{\"late\":true}"),
                expected_updated_at: Some(&revision),
                ..WorkflowRunUpdate::default()
            })
            .await
            .unwrap());
        let stored = repository.get_workflow_run(&run.id).await.unwrap().unwrap();
        assert_eq!(stored.state, "cancelled");
        assert_eq!(stored.results, "[]", "the stale writer changed nothing");
    }
}
