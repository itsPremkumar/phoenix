//! Workflow storage: durable plan graphs, runs, triggers and quarantine.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension, Row};

use crate::store::Store;

/// A reusable plan graph.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// The plan graph, as JSON.
    pub graph: String,
    pub executor: String,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// A versioned plan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowPlanRow {
    pub id: String,
    pub workflow_id: String,
    pub version: i64,
    pub graph: String,
    pub criteria: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub approved_at: Option<String>,
}

/// One execution of a plan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowRunRow {
    pub id: String,
    pub workflow_id: String,
    pub plan_version: i64,
    pub project_id: Option<String>,
    /// `created`, `running`, `waiting`, `suspended`, `completed`, `failed`, `cancelled`.
    pub state: String,
    pub current_node: Option<String>,
    pub results: String,
    pub signals: String,
    pub events: String,
    pub drift: String,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

/// A run event.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowRunEventRow {
    pub id: String,
    pub run_id: String,
    pub seq: i64,
    pub kind: String,
    pub node: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

/// A trigger that starts a workflow.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowTriggerRow {
    pub id: String,
    pub workflow_id: String,
    pub kind: String,
    pub pattern: String,
    pub enabled: bool,
    pub due_at: Option<String>,
    pub last_fired_at: Option<String>,
    pub state: String,
    pub payload: String,
    pub created_at: String,
}

/// A quarantined artefact.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowQuarantineRow {
    pub id: String,
    pub workflow_id: Option<String>,
    pub run_id: Option<String>,
    pub kind: String,
    pub reason: String,
    pub payload: String,
    pub state: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// A worktree held for a run node.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkflowWorktreeRow {
    pub id: String,
    pub run_id: String,
    pub node: String,
    pub path: String,
    pub state: String,
    pub created_at: String,
    pub released_at: Option<String>,
}

impl Store {
    /// Insert a workflow.
    pub async fn insert_workflow(&self, workflow: &WorkflowRow) -> Result<()> {
        let pool = self.pool.clone();
        let workflow = workflow.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO workflows(id, name, description, graph, executor, state, owner_id,
                                          created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        workflow.id,
                        workflow.name,
                        workflow.description,
                        workflow.graph,
                        workflow.executor,
                        workflow.state,
                        workflow.owner_id,
                        workflow.created_at,
                        workflow.updated_at
                    ],
                )
                .map_err(|error| {
                    if is_unique_violation(&error) {
                        PhoenixError::Invalid("a workflow with that name already exists".into())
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

    /// Read a workflow.
    pub async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, description, graph, executor, state, owner_id, created_at,
                            updated_at
                     FROM workflows WHERE id = ?1",
                    params![id],
                    |row| map_workflow(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List workflows.
    pub async fn list_workflows(&self, limit: usize) -> Result<Vec<WorkflowRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, description, graph, executor, state, owner_id,
                                created_at, updated_at
                         FROM workflows ORDER BY created_at ASC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![limit as i64], |row| map_workflow(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a workflow and everything under it.
    pub async fn delete_workflow(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM workflows WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a plan version.
    pub async fn insert_workflow_plan(&self, plan: &WorkflowPlanRow) -> Result<()> {
        let pool = self.pool.clone();
        let plan = plan.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO workflow_plans(id, workflow_id, version, graph, criteria, state,
                                               author, created_at, approved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        plan.id,
                        plan.workflow_id,
                        plan.version,
                        plan.graph,
                        plan.criteria,
                        plan.state,
                        plan.author,
                        plan.created_at,
                        plan.approved_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a workflow's plan versions, newest first.
    pub async fn list_workflow_plans(&self, workflow_id: &str) -> Result<Vec<WorkflowPlanRow>> {
        let pool = self.pool.clone();
        let workflow_id = workflow_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, workflow_id, version, graph, criteria, state, author,
                                created_at, approved_at
                         FROM workflow_plans WHERE workflow_id = ?1 ORDER BY version DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![workflow_id], |row| map_workflow_plan(row))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read one plan version.
    pub async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> Result<Option<WorkflowPlanRow>> {
        let pool = self.pool.clone();
        let workflow_id = workflow_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, workflow_id, version, graph, criteria, state, author, created_at,
                            approved_at
                     FROM workflow_plans WHERE workflow_id = ?1 AND version = ?2",
                    params![workflow_id, version],
                    |row| map_workflow_plan(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a run.
    pub async fn insert_workflow_run(&self, run: &WorkflowRunRow) -> Result<()> {
        let pool = self.pool.clone();
        let run = run.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO workflow_runs(id, workflow_id, plan_version, project_id, state,
                                               current_node, results, signals, events, drift, error,
                                               created_at, updated_at, started_at, ended_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    params![
                        run.id,
                        run.workflow_id,
                        run.plan_version,
                        run.project_id,
                        run.state,
                        run.current_node,
                        run.results,
                        run.signals,
                        run.events,
                        run.drift,
                        run.error,
                        run.created_at,
                        run.updated_at,
                        run.started_at,
                        run.ended_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a run.
    pub async fn get_workflow_run(&self, id: &str) -> Result<Option<WorkflowRunRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, workflow_id, plan_version, project_id, state, current_node, results,
                            signals, events, drift, error, created_at, updated_at, started_at, ended_at
                     FROM workflow_runs WHERE id = ?1",
                    params![id],
                    |row| map_workflow_run(row),
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List runs, optionally for one workflow.
    pub async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRow>> {
        let pool = self.pool.clone();
        let workflow_id = workflow_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, workflow_id, plan_version, project_id, state, current_node,
                                results, signals, events, drift, error, created_at, updated_at,
                                started_at, ended_at
                         FROM workflow_runs
                         WHERE (?1 IS NULL OR workflow_id = ?1)
                         ORDER BY created_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![workflow_id, limit as i64], |row| {
                        map_workflow_run(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a run's state and payload.
    pub async fn update_workflow_run(
        &self,
        id: &str,
        state: Option<&str>,
        current_node: Option<&str>,
        results: Option<&str>,
        signals: Option<&str>,
        events: Option<&str>,
        drift: Option<&str>,
        error: Option<Option<&str>>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.map(str::to_string);
        let current_node = current_node.map(str::to_string);
        let results = results.map(str::to_string);
        let signals = signals.map(str::to_string);
        let events = events.map(str::to_string);
        let drift = drift.map(str::to_string);
        let error = error.map(|value| value.map(str::to_string));
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE workflow_runs SET
                            state = COALESCE(?2, state),
                            current_node = COALESCE(?3, current_node),
                            results = COALESCE(?4, results),
                            signals = COALESCE(?5, signals),
                            events = COALESCE(?6, events),
                            drift = COALESCE(?7, drift),
                            error = COALESCE(?8, error),
                            updated_at = datetime('now')
                         WHERE id = ?1",
                        params![
                            id,
                            state,
                            current_node,
                            results,
                            signals,
                            events,
                            drift,
                            error
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Append a run event and return its sequence number.
    pub async fn append_workflow_run_event(&self, event: &WorkflowRunEventRow) -> Result<i64> {
        let pool = self.pool.clone();
        let event = event.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let seq: i64 = conn
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) + 1 FROM workflow_run_events WHERE run_id = ?1",
                        params![event.run_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                conn.execute(
                    "INSERT INTO workflow_run_events(id, run_id, seq, kind, node, message, payload,
                                                     created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        event.id,
                        event.run_id,
                        seq,
                        event.kind,
                        event.node,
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

    /// List a run's events.
    pub async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunEventRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, run_id, seq, kind, node, message, payload, created_at
                         FROM workflow_run_events WHERE run_id = ?1 ORDER BY seq ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![run_id, limit as i64], |row| {
                        Ok(WorkflowRunEventRow {
                            id: row.get(0)?,
                            run_id: row.get(1)?,
                            seq: row.get(2)?,
                            kind: row.get(3)?,
                            node: row.get(4)?,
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

    /// Insert a trigger.
    pub async fn insert_workflow_trigger(&self, trigger: &WorkflowTriggerRow) -> Result<()> {
        let pool = self.pool.clone();
        let trigger = trigger.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO workflow_triggers(id, workflow_id, kind, pattern, enabled, due_at,
                                                  last_fired_at, state, payload, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        trigger.id,
                        trigger.workflow_id,
                        trigger.kind,
                        trigger.pattern,
                        i64::from(trigger.enabled),
                        trigger.due_at,
                        trigger.last_fired_at,
                        trigger.state,
                        trigger.payload,
                        trigger.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List triggers, optionally for one workflow.
    pub async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> Result<Vec<WorkflowTriggerRow>> {
        let pool = self.pool.clone();
        let workflow_id = workflow_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, workflow_id, kind, pattern, enabled, due_at, last_fired_at, state,
                                payload, created_at
                         FROM workflow_triggers
                         WHERE (?1 IS NULL OR workflow_id = ?1)
                         ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![workflow_id], |row| {
                        Ok(WorkflowTriggerRow {
                            id: row.get(0)?,
                            workflow_id: row.get(1)?,
                            kind: row.get(2)?,
                            pattern: row.get(3)?,
                            enabled: row.get::<_, i64>(4)? != 0,
                            due_at: row.get(5)?,
                            last_fired_at: row.get(6)?,
                            state: row.get(7)?,
                            payload: row.get(8)?,
                            created_at: row.get(9)?,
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

    /// Read a trigger.
    pub async fn get_workflow_trigger(&self, id: &str) -> Result<Option<WorkflowTriggerRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, workflow_id, kind, pattern, enabled, due_at, last_fired_at, state,
                            payload, created_at
                     FROM workflow_triggers WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(WorkflowTriggerRow {
                            id: row.get(0)?,
                            workflow_id: row.get(1)?,
                            kind: row.get(2)?,
                            pattern: row.get(3)?,
                            enabled: row.get::<_, i64>(4)? != 0,
                            due_at: row.get(5)?,
                            last_fired_at: row.get(6)?,
                            state: row.get(7)?,
                            payload: row.get(8)?,
                            created_at: row.get(9)?,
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

    /// Update a trigger's arm state.
    pub async fn set_workflow_trigger_state(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE workflow_triggers SET state = ?2 WHERE id = ?1",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record that a trigger fired.
    pub async fn mark_workflow_trigger_fired(
        &self,
        id: &str,
        due_at: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let due_at = due_at.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE workflow_triggers SET last_fired_at = datetime('now'), due_at = ?2
                         WHERE id = ?1",
                        params![id, due_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a trigger.
    pub async fn delete_workflow_trigger(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM workflow_triggers WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a quarantined artefact.
    pub async fn insert_workflow_quarantine(&self, record: &WorkflowQuarantineRow) -> Result<()> {
        let pool = self.pool.clone();
        let record = record.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO workflow_quarantine(id, workflow_id, run_id, kind, reason, payload,
                                                    state, created_at, resolved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        record.id,
                        record.workflow_id,
                        record.run_id,
                        record.kind,
                        record.reason,
                        record.payload,
                        record.state,
                        record.created_at,
                        record.resolved_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List quarantined artefacts.
    pub async fn list_workflow_quarantine(
        &self,
        limit: usize,
    ) -> Result<Vec<WorkflowQuarantineRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, workflow_id, run_id, kind, reason, payload, state, created_at,
                                resolved_at
                         FROM workflow_quarantine ORDER BY created_at DESC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![limit as i64], |row| {
                        Ok(WorkflowQuarantineRow {
                            id: row.get(0)?,
                            workflow_id: row.get(1)?,
                            run_id: row.get(2)?,
                            kind: row.get(3)?,
                            reason: row.get(4)?,
                            payload: row.get(5)?,
                            state: row.get(6)?,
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

    /// Read a quarantined artefact.
    pub async fn get_workflow_quarantine(&self, id: &str) -> Result<Option<WorkflowQuarantineRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, workflow_id, run_id, kind, reason, payload, state, created_at,
                            resolved_at
                     FROM workflow_quarantine WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(WorkflowQuarantineRow {
                            id: row.get(0)?,
                            workflow_id: row.get(1)?,
                            run_id: row.get(2)?,
                            kind: row.get(3)?,
                            reason: row.get(4)?,
                            payload: row.get(5)?,
                            state: row.get(6)?,
                            created_at: row.get(7)?,
                            resolved_at: row.get(8)?,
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

    /// Resolve a quarantined artefact.
    pub async fn resolve_workflow_quarantine(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE workflow_quarantine SET state = ?2, resolved_at = datetime('now')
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

    /// Record a worktree for a run node.
    pub async fn insert_workflow_worktree(&self, worktree: &WorkflowWorktreeRow) -> Result<()> {
        let pool = self.pool.clone();
        let worktree = worktree.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO workflow_worktrees(id, run_id, node, path, state, created_at,
                                                   released_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        worktree.id,
                        worktree.run_id,
                        worktree.node,
                        worktree.path,
                        worktree.state,
                        worktree.created_at,
                        worktree.released_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a run's worktrees.
    pub async fn list_workflow_worktrees(&self, run_id: &str) -> Result<Vec<WorkflowWorktreeRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, run_id, node, path, state, created_at, released_at
                         FROM workflow_worktrees WHERE run_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![run_id], |row| {
                        Ok(WorkflowWorktreeRow {
                            id: row.get(0)?,
                            run_id: row.get(1)?,
                            node: row.get(2)?,
                            path: row.get(3)?,
                            state: row.get(4)?,
                            created_at: row.get(5)?,
                            released_at: row.get(6)?,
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

    /// Release a worktree.
    pub async fn release_workflow_worktree(&self, run_id: &str, node: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let node = node.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE workflow_worktrees SET state = 'released', released_at = datetime('now')
                         WHERE run_id = ?1 AND node = ?2 AND state = 'held'",
                        params![run_id, node],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

fn map_workflow(row: &Row<'_>) -> rusqlite::Result<WorkflowRow> {
    Ok(WorkflowRow {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        graph: row.get(3)?,
        executor: row.get(4)?,
        state: row.get(5)?,
        owner_id: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn map_workflow_plan(row: &Row<'_>) -> rusqlite::Result<WorkflowPlanRow> {
    Ok(WorkflowPlanRow {
        id: row.get(0)?,
        workflow_id: row.get(1)?,
        version: row.get(2)?,
        graph: row.get(3)?,
        criteria: row.get(4)?,
        state: row.get(5)?,
        author: row.get(6)?,
        created_at: row.get(7)?,
        approved_at: row.get(8)?,
    })
}

fn map_workflow_run(row: &Row<'_>) -> rusqlite::Result<WorkflowRunRow> {
    Ok(WorkflowRunRow {
        id: row.get(0)?,
        workflow_id: row.get(1)?,
        plan_version: row.get(2)?,
        project_id: row.get(3)?,
        state: row.get(4)?,
        current_node: row.get(5)?,
        results: row.get(6)?,
        signals: row.get(7)?,
        events: row.get(8)?,
        drift: row.get(9)?,
        error: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        started_at: row.get(13)?,
        ended_at: row.get(14)?,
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
