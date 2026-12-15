//! One admission path for workflow run occurrences.
//!
//! A run executes immutable plan content: the plan version it is admitted
//! with is pinned in the run row and re-read by the executor at execution
//! time. The manual start path and the trigger path both come through here so
//! they cannot disagree about which plan version runs or whether the run is
//! dispatched.

use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::{
    WorkflowPlanRow, WorkflowRepository, WorkflowRunRow, WorkflowTriggerRow,
};
use serde_json::{json, Value};

use crate::AppState;

/// Resolve the plan version a new run executes: the explicit version when
/// given, otherwise the latest approved plan. An unknown explicit version is
/// refused here, so a run is never admitted against a plan that cannot
/// execute, and an unapproved plan is never executed by default - a caller
/// that wants one must request its version explicitly.
///
/// # Errors
/// [`PhoenixError::NotFound`] for an unknown explicit version,
/// [`PhoenixError::Conflict`] when the workflow has no plan at all or none is
/// approved, and the repository's storage error when plans cannot be read.
pub async fn resolve_plan_version(
    workflows: &dyn WorkflowRepository,
    workflow_id: &str,
    requested: Option<i64>,
) -> Result<i64, PhoenixError> {
    if let Some(version) = requested {
        return match workflows.get_workflow_plan(workflow_id, version).await? {
            Some(_) => Ok(version),
            None => Err(PhoenixError::NotFound {
                entity: "workflow plan",
                id: format!("{workflow_id} v{version}"),
            }),
        };
    }
    let plans = workflows.list_workflow_plans(workflow_id).await?;
    let latest = latest_plan(&plans).ok_or_else(|| {
        PhoenixError::Conflict(format!(
            "workflow `{workflow_id}` has no approved plan; approve a plan version or request one explicitly"
        ))
    })?;
    Ok(latest.version)
}

/// The plan a run defaults to: the newest approved plan. A plan that was never
/// approved is not executable by default.
fn latest_plan(plans: &[WorkflowPlanRow]) -> Option<&WorkflowPlanRow> {
    plans
        .iter()
        .filter(|plan| plan.state == "approved")
        .max_by_key(|plan| plan.version)
}

/// Build the durable run row for an admitted occurrence.
#[must_use]
pub fn new_run(
    workflow_id: &str,
    plan_version: i64,
    project_id: Option<String>,
    signals: String,
) -> WorkflowRunRow {
    WorkflowRunRow {
        id: format!("wfr_{}", uuid::Uuid::now_v7().simple()),
        workflow_id: workflow_id.to_string(),
        plan_version,
        project_id,
        state: "created".into(),
        current_node: None,
        results: "{}".into(),
        signals,
        events: "[]".into(),
        drift: "{}".into(),
        error: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        started_at: None,
        ended_at: None,
    }
}

/// The single dispatch path for admitted runs: kick the executor when one is
/// wired (ledger-only assemblies have none).
pub fn dispatch_run(state: &AppState, run_id: &str) {
    if let Some(executor) = state.workflow_executor.as_ref() {
        crate::workflow_executor::spawn_advance(executor, run_id);
    }
}

/// Admit a run started directly by a caller: resolve the pinned plan, insert
/// the run and dispatch it.
///
/// # Errors
/// The plan-resolution errors of [`resolve_plan_version`] and the repository's
/// storage error when the run cannot be inserted.
pub async fn admit_run(
    state: &AppState,
    workflow_id: &str,
    requested_version: Option<i64>,
    project_id: Option<String>,
    signals: String,
) -> Result<WorkflowRunRow, PhoenixError> {
    let version =
        resolve_plan_version(state.workflows().as_ref(), workflow_id, requested_version).await?;
    let run = new_run(workflow_id, version, project_id, signals);
    state.workflows().insert_workflow_run(&run).await?;
    dispatch_run(state, &run.id);
    Ok(run)
}

/// Admit a trigger occurrence atomically: the repository transaction guards
/// the trigger's enabled/armed state, creates the run and moves the trigger to
/// `fired` together.
///
/// The trigger payload carries the occurrence's `plan_version`, `project_id`
/// and input signals; a payload without a version pins the latest plan.
///
/// # Errors
/// The plan-resolution errors of [`resolve_plan_version`],
/// [`PhoenixError::Conflict`] when the trigger is no longer enabled and armed
/// (nothing was written), and the repository's storage error.
pub async fn admit_trigger_run(
    state: &AppState,
    trigger: &WorkflowTriggerRow,
) -> Result<WorkflowRunRow, PhoenixError> {
    let payload: Value = serde_json::from_str(&trigger.payload).map_err(|error| {
        PhoenixError::Storage(format!("cannot decode the trigger payload: {error}"))
    })?;
    let requested_version = payload.get("plan_version").and_then(Value::as_i64);
    let project_id = payload
        .get("project_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    // The occurrence's input is carried as the run's first signal: the run
    // table has no separate payload column and signals are exactly the
    // external inputs a run receives.
    let carries_input = !payload.is_null() && payload != json!({});
    let signals = if carries_input {
        json!([payload]).to_string()
    } else {
        "[]".to_string()
    };
    let version = resolve_plan_version(
        state.workflows().as_ref(),
        &trigger.workflow_id,
        requested_version,
    )
    .await?;
    let run = new_run(&trigger.workflow_id, version, project_id, signals);
    if !state
        .workflows()
        .admit_trigger_occurrence(&trigger.id, &run)
        .await?
    {
        return Err(PhoenixError::Conflict(format!(
            "trigger `{}` is not enabled and armed; no occurrence was admitted",
            trigger.id
        )));
    }
    dispatch_run(state, &run.id);
    Ok(run)
}
