use crate::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRepository, WorkflowRow, WorkflowRunEventRow,
    WorkflowRunRow, WorkflowRunUpdate, WorkflowTriggerRow, WorkflowWorktreeRow,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use surrealdb::types::SurrealValue;

use crate::{engine::value, SurrealEngine};

/// Bounded retries when an unguarded read-modify-write loses the payload
/// compare-and-set to a concurrent writer. Fenced updates never retry.
const MAX_RUN_UPDATE_ATTEMPTS: u32 = 8;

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
                Some(wf),
                None,
                Some(created),
                Some(version),
                None,
                None,
                Some(r.state.clone()),
                None,
                None,
                None,
                None,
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
    async fn bind_run_project(&self, id: &str, project_id: &str) -> Result<bool> {
        let Some(mut r) = self.get_workflow_run(id).await? else {
            return Ok(false);
        };
        r.project_id = Some(project_id.to_owned());
        r.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let wf = r.workflow_id.clone();
        let created = r.created_at.clone();
        let version = r.plan_version;
        let env = Self::envelope(
            id, &r, Some(wf), None, Some(created), Some(version), None, None,
            Some(r.state.clone()), None, None, None, None,
        )?;
        let rows: Vec<Envelope> = self.engine.query_with(
            "UPDATE phoenix_workflow_run SET payload = $payload, state = $state WHERE record_id = $id RETURN AFTER;",
            vec![("payload", value(env.payload)), ("state", value(r.state.clone())), ("id", value(id.to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(!rows.is_empty())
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
        let rows: Vec<SeqRecord> = self.engine.query_with_at(
            "BEGIN TRANSACTION; LET $previous = (SELECT VALUE seq FROM phoenix_workflow_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1)[0] ?? 0; LET $next = $previous + 1; CREATE type::record('phoenix_workflow_event', $id) CONTENT { record_id: $id, payload: $payload, workflow_id: NONE, run_id: $run, created_at: $created, version: NONE, seq: $next, name: NONE, state: NONE, due_at: NONE, enabled: NONE, node: $node, path: NONE }; RETURN { seq: $next }; COMMIT TRANSACTION;",
            vec![("id",value(e.id.clone())),("payload",value(env.payload)),("run",value(e.run_id.clone())),("created",value(e.created_at.clone())),("node",crate::engine::optional(e.node.clone()))],
            4,
        ).await.map_err(Self::storage)?;
        Ok(rows.first().map(|r| r.seq).unwrap_or(e.seq))
    }
    async fn list_workflow_run_events(
        &self,
        id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunEventRow>> {
        let envelopes: Vec<Envelope> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_workflow_event WHERE run_id = $run ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("run", value(id.to_owned())),
                    ("limit", value(limit.min(10_000) as i64)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        envelopes
            .into_iter()
            .map(|envelope| {
                let mut event: WorkflowRunEventRow = serde_json::from_str(&envelope.payload)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                // The payload was written with a placeholder seq; the database
                // column is the authoritative append order that approval
                // decisions bind to.
                if let Some(seq) = envelope.seq {
                    event.seq = seq;
                }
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
            Some(run.workflow_id.clone()),
            None,
            Some(run.created_at.clone()),
            Some(run.plan_version),
            None,
            None,
            Some(run.state.clone()),
            None,
            None,
            None,
            None,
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
                        if trigger.enabled != Some(true) || trigger.state.as_deref() != Some("armed")
                        {
                            return Ok(false);
                        }
                        let mut row: WorkflowTriggerRow =
                            serde_json::from_str(&trigger.payload).map_err(|error| {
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
