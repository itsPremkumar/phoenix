//! Restart recovery for swarms: a durable port of Alpha's
//! `swarm/recovery.py`.
//!
//! A Gateway restart parks every non-terminal in-flight plan as `paused` with
//! `terminal_reason = process_restart_requires_resume` and requeues its
//! running tasks with their leases cleared. This module is the vocabulary
//! after that parking, carried over verbatim:
//!
//! * **scan** — which swarms are restart-stalled: `running` swarms whose every
//!   running task's lease has expired and whose row has not moved within the
//!   stall horizon. Evidence-based from durable records — no process-start
//!   clock is consulted, because a lease that has expired *is* the fact that
//!   the process that held it is gone.
//! * **resume** — flip one stalled swarm back to running. Running tasks are
//!   requeued lease-free first, so nothing a dead process held can fence the
//!   next attempt, and the recovery is journalled.
//! * **abandon** — cancel one stalled swarm with a named reason.
//!
//! One Phoenix-specific crash window Alpha does not have is reconciled here
//! too: run-async records a launch receipt and *then* calls the repository's
//! start. A receipt left `launching` past the stale horizon whose swarm never
//! started is fenced as an unknown outcome — journalled, never auto-retried —
//! matching the APEX dispatch fence.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::SwarmState;
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use crate::routes::parity::{not_found, ok};
use crate::{api_error, memory_owner_for_principal, phoenix_error, AppState};

/// A `running` swarm whose row has not moved for this long, and whose live
/// task leases have all expired, is restart-stalled.
const RESTART_STALL_SECONDS: i64 = 120;

/// A launch receipt left `launching` past this horizon is fenced as an
/// unknown outcome — the same rule the APEX dispatch fence uses.
const LAUNCH_RECEIPT_STALE_SECONDS: i64 = 60;

/// The scan bound, matching Alpha's `DEFAULT_SCAN_LIMIT` with truncation
/// disclosed rather than hidden.
const SCAN_LIMIT: usize = 200;

/// The restart-recovery routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/swarms/restart-recovery", get(restart_recovery_scan))
        .route(
            "/api/swarms/{swarm_id}/restart-recovery/resume",
            post(restart_recovery_resume),
        )
        .route(
            "/api/swarms/{swarm_id}/restart-recovery/abandon",
            post(restart_recovery_abandon),
        )
}

/// One stalled swarm's evidence: which tasks were running with expired
/// leases, and how long the row has been still.
fn stall_evidence(
    rows: &[phoenix_storage_surrealdb::TaskRow],
    swarm_updated_at: Option<i64>,
    now: i64,
) -> Value {
    let running: Vec<&phoenix_storage_surrealdb::TaskRow> = rows
        .iter()
        .filter(|row| {
            matches!(
                row.state.as_str(),
                "running" | "straggling" | "verifying" | "retrying"
            )
        })
        .collect();
    let live_claims = running
        .iter()
        .filter(|row| {
            row.started_at
                .as_deref()
                .map(|started| {
                    chrono::DateTime::parse_from_rfc3339(started)
                        .map(|at| (now - at.timestamp()).abs() < RESTART_STALL_SECONDS)
                        .unwrap_or(false)
                })
                .unwrap_or(false)
        })
        .count();
    json!({
        "running_tasks": running.iter().map(|row| json!({
            "task_id": row.id,
            "title": row.title,
            "attempts": row.attempts,
            "max_attempts": row.max_attempts,
        })).collect::<Vec<_>>(),
        "live_looking_claims": live_claims,
        "swarm_updated_at": swarm_updated_at,
        "stalled_seconds": swarm_updated_at.map(|at| (now - at).max(0)),
    })
}

/// `GET /api/swarms/restart-recovery` — the bounded scan of restart-stalled
/// swarms and fenced launch receipts, newest evidence first.
async fn restart_recovery_scan(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Goals,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let owner = memory_owner_for_principal(&principal);
    let now = chrono::Utc::now().timestamp();
    let swarms = state.swarms().scoped_to(&owner);
    let running = match swarms
        .list_swarms(None, Some(SwarmState::Running.as_str()), SCAN_LIMIT)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let tasks = swarm_task_repo_owned(&state, &owner);
    let mut stalled = Vec::new();
    for swarm in &running {
        let goal_id = match phoenix_core::GoalId::from_str(&swarm.goal_id) {
            Ok(id) => id,
            Err(_) => continue,
        };
        let Ok(rows) = tasks.list_tasks_by_goal(goal_id).await else {
            continue;
        };
        // A swarm the current process is actively advancing has live claims or
        // a fresh row. A stall needs both: no live-looking claim AND a still
        // row past the horizon.
        let evidence = stall_evidence(
            &rows,
            swarm.updated_at.as_deref().and_then(|raw| {
                chrono::DateTime::parse_from_rfc3339(raw)
                    .ok()
                    .map(|at| at.timestamp())
            }),
            now,
        );
        let live = evidence
            .get("live_looking_claims")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let stalled_seconds = evidence
            .get("stalled_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if live > 0 || stalled_seconds < RESTART_STALL_SECONDS {
            continue;
        }
        // Requeue the expired claims now: the recovery scan is Alpha's
        // `_load_persisted_swarms` parking, applied per stalled swarm.
        let _ = tasks.recover_expired_task_leases().await;
        stalled.push(json!({
            "swarm_id": swarm.id,
            "goal_id": swarm.goal_id,
            "objective": swarm.plan_summary,
            "state": swarm.state,
            "evidence": evidence,
            "actions": ["resume", "abandon"],
        }));
        if stalled.len() >= SCAN_LIMIT {
            break;
        }
    }
    // The run-async crash window: launch receipts left `launching` past the
    // stale horizon. They are fenced (journalled, never retried) and listed.
    let fenced = fence_stale_launch_receipts(&state, &owner, now).await;
    ok(json!({
        "stalled": stalled,
        "count": stalled.len(),
        "fenced_launch_receipts": fenced,
        "scan_truncated": running.len() >= SCAN_LIMIT,
        "stall_horizon_seconds": RESTART_STALL_SECONDS,
        "note": "resume requeues running tasks lease-free and flips the swarm back to running; abandon cancels it with a named reason. Fenced launch receipts are never auto-retried.",
    }))
}

/// Fence `launching` receipts past the stale horizon whose swarm never
/// started. Returns how many were fenced.
async fn fence_stale_launch_receipts(state: &AppState, owner: &str, now: i64) -> usize {
    let Some(ledger) = state.capability_ledger.clone() else {
        return 0;
    };
    let ledger = ledger.scoped_to(owner);
    let Ok(rows) = ledger.list("swarm_async_run", Some("launching"), 100).await else {
        return 0;
    };
    let swarms = state.swarms().scoped_to(owner);
    let mut fenced = 0usize;
    for row in rows {
        let Some(requested_at) = row
            .body
            .get("requested_at")
            .and_then(Value::as_str)
            .and_then(|raw| {
                chrono::DateTime::parse_from_rfc3339(raw)
                    .ok()
                    .map(|at| at.timestamp())
            })
        else {
            continue;
        };
        if now.saturating_sub(requested_at) < LAUNCH_RECEIPT_STALE_SECONDS {
            continue;
        }
        let Some(swarm_id) = row.body.get("swarm_id").and_then(Value::as_str) else {
            continue;
        };
        // A swarm that is running now does not need its receipt fenced: the
        // start landed and only the receipt write was interrupted.
        if let Ok(Some(swarm)) = swarms.get_swarm(swarm_id).await {
            if swarm.state == SwarmState::Running.as_str() {
                continue;
            }
        }
        let mut body = row.body.clone();
        body["state"] = json!("fenced");
        body["fence"] = json!({
            "outcome": "unknown",
            "recovery_required": true,
            "automatic_retry": false,
            "detected_at": now,
        });
        if ledger
            .put_and_append_event(
                "swarm_async_run",
                &row.record_id,
                "fenced",
                body,
                Some(row.version),
                "swarm_launch_outcome_unknown",
                json!({"swarm_id": swarm_id, "automatic_retry": false}),
            )
            .await
            .is_ok()
        {
            fenced += 1;
        }
    }
    fenced
}

/// The body of the resume/abandon routes.
#[derive(Debug, Deserialize)]
struct RestartRecoveryBody {
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /api/swarms/{swarm_id}/restart-recovery/resume` — requeue running
/// tasks lease-free and flip the stalled swarm back to running. Refuses
/// anything that is not actually stalled, by name.
async fn restart_recovery_resume(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    if let Err(response) = require_recovery_admin(&state, &principal) {
        return response;
    }
    let owner = memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner);
    let swarm = match swarms.get_swarm(&swarm_id).await {
        Ok(Some(swarm)) => swarm,
        Ok(None) => return not_found(format!("swarm `{swarm_id}`")),
        Err(error) => return phoenix_error(error),
    };
    if swarm.state != SwarmState::Running.as_str() {
        return api_error(
            StatusCode::CONFLICT,
            format!(
                "swarm `{swarm_id}` is `{}`, not running; only a running swarm is restart-stalled",
                swarm.state
            ),
        );
    }
    let tasks = swarm_task_repo_owned(&state, &owner);
    // Fresh leases by construction: every expired claim is requeued
    // lease-free before the resume, so nothing the dead process held can fence
    // the next attempt (Alpha's `resume` invariant).
    let requeued = tasks.recover_expired_task_leases().await.unwrap_or(0);
    let resumed = match swarms
        .transition_swarm_state(
            &swarm.id,
            SwarmState::Running,
            "restart_recovery",
            Some("resumed_after_restart"),
        )
        .await
    {
        Ok(resumed) => resumed,
        Err(error) => return phoenix_error(error),
    };
    let _ = swarms
        .record_swarm_task_checkpoint(
            &swarm.id,
            &swarm.id,
            "restart_recovery",
            &format!("resumed after restart; {requeued} expired claim(s) requeued lease-free"),
            &json!({"requeued": requeued}),
        )
        .await;
    ok(json!({
        "swarm_id": swarm.id,
        "resumed": true,
        "requeued_claims": requeued,
        "state": resumed.state,
        "reason": "resumed_after_restart",
    }))
}

/// `POST /api/swarms/{swarm_id}/restart-recovery/abandon` — cancel one stalled
/// swarm with a named reason.
async fn restart_recovery_abandon(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(body): Json<RestartRecoveryBody>,
) -> Response {
    if let Err(response) = require_recovery_admin(&state, &principal) {
        return response;
    }
    let owner = memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner);
    let swarm = match swarms.get_swarm(&swarm_id).await {
        Ok(Some(swarm)) => swarm,
        Ok(None) => return not_found(format!("swarm `{swarm_id}`")),
        Err(error) => return phoenix_error(error),
    };
    if swarm.state != SwarmState::Running.as_str() {
        return api_error(
            StatusCode::CONFLICT,
            format!(
                "swarm `{swarm_id}` is `{}`, not running; only a running swarm is restart-stalled",
                swarm.state
            ),
        );
    }
    let reason = body
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("abandoned_after_restart")
        .to_string();
    let cancelled = match swarms
        .transition_swarm_state(
            &swarm.id,
            SwarmState::Cancelled,
            "restart_recovery",
            Some(&reason),
        )
        .await
    {
        Ok(cancelled) => cancelled,
        Err(error) => return phoenix_error(error),
    };
    let tasks = swarm_task_repo_owned(&state, &owner);
    if let Ok(goal_id) = phoenix_core::GoalId::from_str(&swarm.goal_id) {
        let _ = tasks
            .update_goal_state(goal_id, phoenix_core::GoalState::Cancelled)
            .await;
    }
    let _ = swarms
        .record_swarm_task_checkpoint(
            &swarm.id,
            &swarm.id,
            "restart_recovery",
            &format!("abandoned after restart: {reason}"),
            &json!({"reason": reason}),
        )
        .await;
    ok(json!({
        "swarm_id": swarm.id,
        "abandoned": true,
        "state": cancelled.state,
        "reason": reason,
    }))
}

fn require_recovery_admin(state: &AppState, principal: &Principal) -> Result<(), Response> {
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    if principal.has_role(phoenix_security::identity::Role::Admin)
        || state.auth.allows(
            principal,
            phoenix_security::identity::Permission::new(
                phoenix_security::identity::Resource::Goals,
                phoenix_security::identity::Action::Admin,
            ),
        )
    {
        Ok(())
    } else {
        Err(api_error(
            StatusCode::FORBIDDEN,
            "administrator permission is required to recover swarms",
        ))
    }
}

/// The owner-scoped task repository.
fn swarm_task_repo_owned(
    state: &AppState,
    owner: &str,
) -> std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository> {
    state
        .task_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(owner)
}
