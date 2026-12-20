use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::{PhoenixError, SwarmState};
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use crate::routes::parity::{not_found, ok};
use crate::{api_error, memory_owner_for_principal, phoenix_error, AppState};

const RESTART_STALL_SECONDS: i64 = 120;

const LAUNCH_RECEIPT_STALE_SECONDS: i64 = 60;

const SCAN_LIMIT: usize = 200;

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

fn timestamp_of(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.timestamp())
}

/// One running task as the scan reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RunningTaskEvidence {
    task_id: String,
    title: String,
    attempts: i64,
    max_attempts: i64,
}

/// Read-only "is this swarm restart-stalled?" evidence. The scan reports it
/// and the abandon guard re-checks it, so the two decisions cannot drift.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StallEvidence {
    running_tasks: Vec<RunningTaskEvidence>,
    live_looking_claims: usize,
    swarm_updated_at: Option<i64>,
    stalled_seconds: i64,
}

impl StallEvidence {
    fn collect(
        rows: &[phoenix_storage_surrealdb::TaskRow],
        swarm_updated_at: Option<i64>,
        now: i64,
    ) -> Self {
        let running: Vec<&phoenix_storage_surrealdb::TaskRow> = rows
            .iter()
            .filter(|row| {
                matches!(
                    row.state.as_str(),
                    "running" | "straggling" | "verifying" | "retrying"
                )
            })
            .collect();
        let live_looking_claims = running
            .iter()
            .filter(|row| {
                row.started_at
                    .as_deref()
                    .and_then(timestamp_of)
                    .is_some_and(|at| (now - at).abs() < RESTART_STALL_SECONDS)
            })
            .count();
        Self {
            running_tasks: running
                .iter()
                .map(|row| RunningTaskEvidence {
                    task_id: row.id.clone(),
                    title: row.title.clone(),
                    attempts: row.attempts,
                    max_attempts: row.max_attempts,
                })
                .collect(),
            live_looking_claims,
            swarm_updated_at,
            stalled_seconds: swarm_updated_at.map_or(0, |at| (now - at).max(0)),
        }
    }

    /// The single stall rule shared by the scan and the abandon guard.
    fn is_stalled(&self) -> bool {
        self.live_looking_claims == 0 && self.stalled_seconds >= RESTART_STALL_SECONDS
    }

    fn to_json(&self) -> Value {
        json!({
            "running_tasks": self.running_tasks.iter().map(|task| json!({
                "task_id": task.task_id,
                "title": task.title,
                "attempts": task.attempts,
                "max_attempts": task.max_attempts,
            })).collect::<Vec<_>>(),
            "live_looking_claims": self.live_looking_claims,
            "swarm_updated_at": self.swarm_updated_at,
            "stalled_seconds": self.stalled_seconds,
        })
    }
}

/// Typed refusal for a restart-recovery abandon that the stall evidence does
/// not justify.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AbandonRefusal {
    LiveClaims { live_looking_claims: usize },
    RecentlyActive { stalled_seconds: i64 },
}

impl AbandonRefusal {
    fn message(&self, swarm_id: &str) -> String {
        match self {
            Self::LiveClaims {
                live_looking_claims,
            } => format!(
                "swarm `{swarm_id}` has {live_looking_claims} live-looking task claim(s); it is not restart-stalled"
            ),
            Self::RecentlyActive { stalled_seconds } => format!(
                "swarm `{swarm_id}` was updated {stalled_seconds}s ago; it is not restart-stalled (horizon {RESTART_STALL_SECONDS}s)"
            ),
        }
    }
}

/// Abandon cancels a swarm only when the same evidence the scan reports says
/// it is stalled; anything else is refused before a state change.
fn abandon_guard(evidence: &StallEvidence) -> Result<(), AbandonRefusal> {
    if evidence.live_looking_claims > 0 {
        return Err(AbandonRefusal::LiveClaims {
            live_looking_claims: evidence.live_looking_claims,
        });
    }
    if evidence.stalled_seconds < RESTART_STALL_SECONDS {
        return Err(AbandonRefusal::RecentlyActive {
            stalled_seconds: evidence.stalled_seconds,
        });
    }
    Ok(())
}

/// Why a restart-recovery resume was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResumeRefusal {
    state: String,
}

impl ResumeRefusal {
    fn message(&self, swarm_id: &str) -> String {
        format!(
            "swarm `{swarm_id}` is `{}`, not running; only a running swarm is restart-stalled",
            self.state
        )
    }
}

/// The resume decision is taken before any side effect. A running swarm has no
/// legal transition to make (the kernel table forbids running -> running), so
/// it only recovers expired leases; any other state is refused untouched.
fn resume_guard(state: &str) -> Result<(), ResumeRefusal> {
    if state == SwarmState::Running.as_str() {
        Ok(())
    } else {
        Err(ResumeRefusal {
            state: state.to_owned(),
        })
    }
}

#[derive(Debug)]
enum ResumeFailure {
    Refused(ResumeRefusal),
    Storage(PhoenixError),
}

/// Recovers the leases only after the guard admits the swarm, and exactly
/// once: an illegal state never reaches the recovery side effect.
async fn recover_resumed_leases<F, Fut>(state: &str, recover: F) -> Result<usize, ResumeFailure>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = phoenix_core::Result<usize>>,
{
    resume_guard(state).map_err(ResumeFailure::Refused)?;
    recover().await.map_err(ResumeFailure::Storage)
}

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
        let evidence = StallEvidence::collect(
            &rows,
            swarm.updated_at.as_deref().and_then(timestamp_of),
            now,
        );
        if !evidence.is_stalled() {
            continue;
        }
        let lease_recovery = match tasks.recover_expired_task_leases().await {
            Ok(recovered) => json!({ "recovered": recovered }),
            Err(error) => json!({ "error": error.public_message() }),
        };
        stalled.push(json!({
            "swarm_id": swarm.id,
            "goal_id": swarm.goal_id,
            "objective": swarm.plan_summary,
            "state": swarm.state,
            "evidence": evidence.to_json(),
            "lease_recovery": lease_recovery,
            "actions": ["resume", "abandon"],
        }));
        if stalled.len() >= SCAN_LIMIT {
            break;
        }
    }
    let fenced = fence_stale_launch_receipts(&state, &owner, now).await;
    ok(json!({
        "stalled": stalled,
        "count": stalled.len(),
        "fenced_launch_receipts": fenced,
        "scan_truncated": running.len() >= SCAN_LIMIT,
        "stall_horizon_seconds": RESTART_STALL_SECONDS,
        "note": "resume requeues expired task leases for a running swarm without a state transition; abandon cancels only a swarm this scan reports stalled. Fenced launch receipts are never auto-retried.",
    }))
}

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
            .and_then(timestamp_of)
        else {
            continue;
        };
        if now.saturating_sub(requested_at) < LAUNCH_RECEIPT_STALE_SECONDS {
            continue;
        }
        let Some(swarm_id) = row.body.get("swarm_id").and_then(Value::as_str) else {
            continue;
        };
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

#[derive(Debug, Deserialize)]
struct RestartRecoveryBody {
    #[serde(default)]
    reason: Option<String>,
}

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
    let tasks = swarm_task_repo_owned(&state, &owner);
    let requeued =
        match recover_resumed_leases(&swarm.state, || tasks.recover_expired_task_leases()).await {
            Ok(requeued) => requeued,
            Err(ResumeFailure::Refused(refusal)) => {
                return api_error(StatusCode::CONFLICT, refusal.message(&swarm_id))
            }
            Err(ResumeFailure::Storage(error)) => return phoenix_error(error),
        };
    ok(json!({
        "swarm_id": swarm.id,
        "resumed": true,
        "requeued_claims": requeued,
        "state": SwarmState::Running.as_str(),
        "reason": "resumed_after_restart",
    }))
}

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
    let goal_id = match phoenix_core::GoalId::from_str(&swarm.goal_id) {
        Ok(goal_id) => goal_id,
        Err(_) => {
            return api_error(
                StatusCode::CONFLICT,
                format!(
                    "swarm `{swarm_id}` has an unreadable goal id `{}`; refusing to abandon without stall evidence",
                    swarm.goal_id
                ),
            )
        }
    };
    let tasks = swarm_task_repo_owned(&state, &owner);
    let rows = match tasks.list_tasks_by_goal(goal_id).await {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let now = chrono::Utc::now().timestamp();
    let evidence = StallEvidence::collect(
        &rows,
        swarm.updated_at.as_deref().and_then(timestamp_of),
        now,
    );
    if let Err(refusal) = abandon_guard(&evidence) {
        return api_error(StatusCode::CONFLICT, refusal.message(&swarm_id));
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
    let goal_cancelled = match tasks
        .update_goal_state(goal_id, phoenix_core::GoalState::Cancelled)
        .await
    {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                swarm_id = %swarm.id,
                error = %error,
                "swarm abandoned but its goal could not be marked cancelled"
            );
            false
        }
    };
    ok(json!({
        "swarm_id": swarm.id,
        "abandoned": true,
        "state": cancelled.state,
        "reason": reason,
        "goal_cancelled": goal_cancelled,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn timestamp(seconds: i64) -> String {
        chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
            .expect("a valid test timestamp")
            .to_rfc3339()
    }

    fn task(state: &str, started_at: Option<i64>) -> phoenix_storage_surrealdb::TaskRow {
        phoenix_storage_surrealdb::TaskRow {
            id: format!("task_{state}"),
            title: format!("{state} task"),
            state: state.to_owned(),
            attempts: 1,
            max_attempts: 3,
            started_at: started_at.map(timestamp),
            ..phoenix_storage_surrealdb::TaskRow::default()
        }
    }

    #[tokio::test]
    async fn resume_on_a_running_swarm_recovers_leases_exactly_once() {
        let recoveries = AtomicUsize::new(0);
        let counter = &recoveries;
        let recovered = recover_resumed_leases("running", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(4)
        })
        .await;
        assert!(
            matches!(recovered, Ok(4)),
            "expected four recovered leases, got {recovered:?}"
        );
        assert_eq!(recoveries.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn resume_on_an_illegal_state_leaves_the_leases_untouched() {
        let recoveries = AtomicUsize::new(0);
        let counter = &recoveries;
        let outcome = recover_resumed_leases("completed", move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(4)
        })
        .await;
        assert!(
            matches!(outcome, Err(ResumeFailure::Refused(_))),
            "expected a refusal, got {outcome:?}"
        );
        assert_eq!(recoveries.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn abandon_refuses_a_healthy_running_swarm_with_live_claims() {
        let now = 1_800_000_000;
        let rows = vec![task("running", Some(now - 5))];
        let evidence = StallEvidence::collect(&rows, Some(now - 10), now);
        assert_eq!(evidence.live_looking_claims, 1);
        assert!(!evidence.is_stalled());
        assert_eq!(
            abandon_guard(&evidence),
            Err(AbandonRefusal::LiveClaims {
                live_looking_claims: 1
            })
        );
    }

    #[test]
    fn abandon_refuses_a_recently_updated_swarm() {
        let now = 1_800_000_000;
        let evidence = StallEvidence::collect(&[], Some(now - 30), now);
        assert_eq!(
            abandon_guard(&evidence),
            Err(AbandonRefusal::RecentlyActive {
                stalled_seconds: 30
            })
        );
    }

    #[test]
    fn abandon_refuses_a_swarm_without_an_updated_at() {
        let evidence = StallEvidence::collect(&[], None, 1_800_000_000);
        assert_eq!(
            abandon_guard(&evidence),
            Err(AbandonRefusal::RecentlyActive { stalled_seconds: 0 })
        );
    }

    #[test]
    fn abandon_admits_a_stalled_swarm() {
        let now = 1_800_000_000;
        let rows = vec![task("running", Some(now - RESTART_STALL_SECONDS - 60))];
        let evidence = StallEvidence::collect(&rows, Some(now - RESTART_STALL_SECONDS - 1), now);
        assert_eq!(evidence.live_looking_claims, 0);
        assert!(evidence.is_stalled());
        assert_eq!(abandon_guard(&evidence), Ok(()));
    }
}
