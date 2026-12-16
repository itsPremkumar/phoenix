use crate::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRepository, WorkflowRow, WorkflowRunEventRow,
    WorkflowRunRow, WorkflowRunUpdate, WorkflowTriggerRow, WorkflowWorktreeRow,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use surrealdb::types::SurrealValue;

use crate::{engine::value, CountedTransaction, SurrealEngine, SurrealError, SurrealResult};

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

#[derive(Debug, Clone, SurrealValue)]
struct SeqRecord {
    seq: i64,
}

#[derive(Clone)]
pub struct SurrealWorkflowRepository {
    engine: SurrealEngine,
}

impl SurrealWorkflowRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        let message = error.to_string();
        if message.to_ascii_lowercase().contains("unique")
            || message.to_ascii_lowercase().contains("already exists")
        {
            PhoenixError::Invalid("a workflow with that name already exists".into())
        } else {
            PhoenixError::Storage(message)
        }
    }

    fn envelope<T: Serialize>(
        id: &str,
        row: &T,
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
    ) -> Result<Envelope> {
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
        workflow: Option<String>,
        run: Option<String>,
        created: Option<String>,
        version: Option<i64>,
        seq: Option<i64>,
        name: Option<String>,
        state: Option<String>,
        due: Option<String>,
        enabled: Option<bool>,
        node: Option<String>,
        path: Option<String>,
    ) -> Result<()> {
        let env = Self::envelope(
            id, row, workflow, run, created, version, seq, name, state, due, enabled, node, path,
        )?;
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

    async fn one<T: DeserializeOwned>(&self, table: &str, id: &str) -> Result<Option<T>> {
        let rows: Vec<Envelope> = self
            .engine
            .query_with(
                &format!("SELECT * FROM {table} WHERE record_id = $id LIMIT 1;"),
                vec![("id", value(id.to_owned()))],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter()
            .next()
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
            Some(row.workflow_id.clone()),
            None,
            Some(row.created_at.clone()),
            Some(row.plan_version),
            None,
            None,
            Some(row.state.clone()),
            None,
            None,
            None,
            None,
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
            None,
            None,
            Some(r.created_at.clone()),
            None,
            None,
            Some(r.name.clone()),
            Some(r.state.clone()),
            None,
            None,
            None,
            None,
        )
        .await
    }
    async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowRow>> {
        self.one("phoenix_workflow", id).await
    }
    async fn list_workflows(&self, limit: usize) -> Result<Vec<WorkflowRow>> {
        self.list(
            "phoenix_workflow",
            "true ORDER BY created_at ASC LIMIT $limit",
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
            Some(r.workflow_id.clone()),
            None,
            Some(r.created_at.clone()),
            Some(r.version),
            None,
            None,
            Some(r.state.clone()),
            None,
            None,
            None,
            None,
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
        rows.sort_by(|a: &WorkflowPlanRow, b| b.version.cmp(&a.version));
        Ok(rows)
    }
    async fn get_workflow_plan(&self, id: &str, version: i64) -> Result<Option<WorkflowPlanRow>> {
        Ok(self
            .list_workflow_plans(id)
            .await?
            .into_iter()
            .find(|p| p.version == version))
    }
    async fn insert_workflow_run(&self, r: &WorkflowRunRow) -> Result<()> {
        self.create(
            "phoenix_workflow_run",
            &r.id,
            r,
            Some(r.workflow_id.clone()),
            None,
            Some(r.created_at.clone()),
            Some(r.plan_version),
            None,
            None,
            Some(r.state.clone()),
            None,
            None,
            None,
            None,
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
            "($workflow = NONE OR workflow_id = $workflow) ORDER BY created_at DESC LIMIT $limit",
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
        } = update;
        // Own the borrowed fields: the retry may run the merge more than once.
        let state = state.map(str::to_owned);
        let node = node.map(str::to_owned);
        let results = results.map(str::to_owned);
        let signals = signals.map(str::to_owned);
        let events = events.map(str::to_owned);
        let drift = drift.map(str::to_owned);
        let error = error.map(|value| value.map(str::to_owned));
        let ended_at = ended_at.map(|value| value.map(str::to_owned));
        self.update_run_guarded(id, move |r| {
            if let Some(v) = &state {
                r.state = v.clone();
            }
            if let Some(v) = &node {
                r.current_node = Some(v.clone());
            }
            if let Some(v) = &results {
                r.results = v.clone();
            }
            if let Some(v) = &signals {
                r.signals = v.clone();
            }
            if let Some(v) = &events {
                r.events = v.clone();
            }
            if let Some(v) = &drift {
                r.drift = v.clone();
            }
            if let Some(v) = &error {
                r.error = v.clone();
            }
            if let Some(v) = &ended_at {
                r.ended_at = v.clone();
            }
            Ok(())
        })
        .await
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
            None,
            Some(e.run_id.clone()),
            Some(e.created_at.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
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
            Some(r.workflow_id.clone()),
            None,
            Some(r.created_at.clone()),
            None,
            None,
            None,
            Some(r.state.clone()),
            r.due_at.clone(),
            Some(r.enabled),
            None,
            None,
        )
        .await
    }
    async fn list_workflow_triggers(&self, id: Option<&str>) -> Result<Vec<WorkflowTriggerRow>> {
        self.list(
            "phoenix_workflow_trigger",
            "($workflow = NONE OR workflow_id = $workflow) ORDER BY created_at ASC",
            vec![("workflow", crate::engine::optional(id.map(str::to_owned)))],
        )
        .await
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
            Some(wf),
            None,
            Some(created),
            None,
            None,
            None,
            Some(state.into()),
            due,
            Some(enabled),
            None,
            None,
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
            Some(wf),
            None,
            Some(created),
            None,
            None,
            None,
            Some(state),
            r.due_at.clone(),
            Some(enabled),
            None,
            None,
        )?;
        let rows:Vec<Envelope>=self.engine.query_with("UPDATE phoenix_workflow_trigger SET payload=$payload,due_at=$due WHERE record_id=$id RETURN AFTER;",vec![("payload",value(env.payload)),("due",crate::engine::optional(r.due_at)),("id",value(id.to_owned()))]).await.map_err(Self::storage)?;
        Ok(!rows.is_empty())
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
            r.workflow_id.clone(),
            r.run_id.clone(),
            Some(r.created_at.clone()),
            None,
            None,
            None,
            Some(r.state.clone()),
            None,
            None,
            None,
            None,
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
        let Some(mut r) = self.get_workflow_quarantine(id).await? else {
            return Ok(false);
        };
        r.state = state.into();
        r.resolved_at = Some(chrono::Utc::now().to_rfc3339());
        let env = Self::envelope(
            id,
            &r,
            r.workflow_id.clone(),
            r.run_id.clone(),
            Some(r.created_at.clone()),
            None,
            None,
            None,
            Some(state.into()),
            None,
            None,
            None,
            None,
        )?;
        let rows:Vec<Envelope>=self.engine.query_with("UPDATE phoenix_workflow_quarantine SET payload=$payload,state=$state WHERE record_id=$id RETURN AFTER;",vec![("payload",value(env.payload)),("state",value(state.to_owned())),("id",value(id.to_owned()))]).await.map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
    async fn insert_workflow_worktree(&self, r: &WorkflowWorktreeRow) -> Result<()> {
        self.create(
            "phoenix_workflow_worktree",
            &r.id,
            r,
            None,
            Some(r.run_id.clone()),
            Some(r.created_at.clone()),
            None,
            None,
            None,
            Some(r.state.clone()),
            None,
            None,
            Some(r.node.clone()),
            Some(r.path.clone()),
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
            None,
            Some(r.run_id.clone()),
            Some(r.created_at.clone()),
            None,
            None,
            None,
            Some(r.state.clone()),
            None,
            None,
            Some(r.node.clone()),
            Some(r.path.clone()),
        )?;
        let updated:Vec<Envelope>=self.engine.query_with("UPDATE phoenix_workflow_worktree SET payload=$payload,state='released' WHERE record_id=$id AND state='held' RETURN AFTER;",vec![("payload",value(env.payload)),("id",value(r.id))]).await.map_err(Self::storage)?;
        Ok(!updated.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_run(id: &str) -> WorkflowRunRow {
        WorkflowRunRow {
            id: id.to_owned(),
            workflow_id: "workflow-1".to_owned(),
            plan_version: 1,
            project_id: None,
            state: "running".to_owned(),
            current_node: Some("node-a".to_owned()),
            results: "{}".to_owned(),
            signals: "{}".to_owned(),
            events: "[]".to_owned(),
            drift: "{}".to_owned(),
            error: None,
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            updated_at: None,
            started_at: Some("2026-01-01T00:00:01Z".to_owned()),
            ended_at: None,
        }
    }

    /// An exhausted conflict budget surfaces as a typed conflict, not as a
    /// generic storage error (the F3 bot patch returns the same variant).
    #[test]
    fn an_exhausted_run_update_is_a_typed_conflict() {
        let error = SurrealWorkflowRepository::run_update_conflict("run-1", 3, "write conflict");
        assert!(matches!(error, PhoenixError::Conflict(_)), "{error:?}");
    }

    /// Two tasks update different fields of the same run at the same time.
    /// Without a version predicate the last writer wins and the other field is
    /// lost; with the guarded update the loser retries, re-reads and merges.
    #[tokio::test]
    async fn concurrent_run_updates_never_lose_a_field() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealWorkflowRepository::new(engine);
        let run = sample_run("run-concurrent");
        repository.insert_workflow_run(&run).await.unwrap();

        for round in 0..10 {
            let results = format!("{{\"round\":{round},\"results\":true}}");
            let signals = format!("{{\"round\":{round},\"signals\":true}}");
            let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(3));
            let first = {
                let repository = repository.clone();
                let barrier = barrier.clone();
                let results = results.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    repository
                        .update_workflow_run(WorkflowRunUpdate {
                            id: "run-concurrent",
                            results: Some(&results),
                            ..WorkflowRunUpdate::default()
                        })
                        .await
                })
            };
            let second = {
                let repository = repository.clone();
                let barrier = barrier.clone();
                let signals = signals.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    repository
                        .update_workflow_run(WorkflowRunUpdate {
                            id: "run-concurrent",
                            signals: Some(&signals),
                            ..WorkflowRunUpdate::default()
                        })
                        .await
                })
            };
            barrier.wait().await;
            assert!(first.await.unwrap().unwrap(), "round {round}: first update");
            assert!(
                second.await.unwrap().unwrap(),
                "round {round}: second update"
            );

            let stored = repository.get_workflow_run(&run.id).await.unwrap().unwrap();
            assert_eq!(
                stored.results, results,
                "round {round}: the results update was lost"
            );
            assert_eq!(
                stored.signals, signals,
                "round {round}: the signals update was lost"
            );
        }
    }
}
