//! Fleet HTTP surface.
//!
//! `/batches/summary` reports the owner-scoped durable batch rows instead of
//! fixed zeros. The route keeps the original `active_batches` /
//! `completed_batches` keys and adds the remaining durable states. When a host
//! activates the plugin without a batch repository, the response says so with
//! `available: false` rather than presenting zeros as measurements.

use std::sync::Arc;

use axum::{
    extract::{Extension, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use phoenix_storage_surrealdb::{BatchRepository, BatchStateCounts};
use serde_json::{json, Value};

/// Router state. `batches` is optional only so the historical
/// `create_router()` entry point keeps compiling; a durable repository is the
/// supported configuration.
#[derive(Clone)]
pub struct FleetApiState {
    batches: Option<Arc<dyn BatchRepository>>,
    policy: Arc<RbacPolicy>,
}

impl FleetApiState {
    pub fn durable(batches: Arc<dyn BatchRepository>, policy: Arc<RbacPolicy>) -> Self {
        Self {
            batches: Some(batches),
            policy,
        }
    }

    pub fn batches(&self) -> Option<&Arc<dyn BatchRepository>> {
        self.batches.as_ref()
    }
}

/// Compatibility router without a durable source. The summary is explicitly
/// marked unavailable; it never reports invented counts.
pub fn create_router() -> Router {
    let state = FleetApiState {
        batches: None,
        policy: Arc::new(RbacPolicy::default_policy()),
    };
    Router::new()
        .route("/health", get(health_check))
        .route("/batches/summary", get(get_batches_summary))
        .with_state(state)
}

/// Durable fleet router backed by the owner-scoped batch repository.
pub fn create_router_with_batches(
    batches: Arc<dyn BatchRepository>,
    policy: Arc<RbacPolicy>,
) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/batches/summary", get(get_batches_summary))
        .with_state(FleetApiState::durable(batches, policy))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.fleet.core",
        "version": env!("CARGO_PKG_VERSION")
    }))
    .into_response()
}

/// The summary envelope. `active_batches` and `completed_batches` keep their
/// original names and types; the other states are additive.
pub fn batches_summary_json(
    counts: BatchStateCounts,
    scope: Option<&str>,
    available: bool,
) -> Value {
    json!({
        "active_batches": counts.running,
        "completed_batches": counts.completed,
        "queued_batches": counts.planning,
        "failed_batches": counts.failed,
        "cancelled_batches": counts.cancelled,
        "total_batches": counts.total(),
        "available": available,
        "scope": scope,
    })
}

async fn get_batches_summary(
    State(state): State<FleetApiState>,
    Extension(principal): Extension<Principal>,
) -> Response {
    if !state.policy.allows(
        &principal,
        Permission::new(Resource::Subagents, Action::Read),
    ) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "subagent read permission required"})),
        )
            .into_response();
    }
    let Some(repository) = state.batches.as_ref() else {
        return Json(batches_summary_json(
            BatchStateCounts::default(),
            None,
            false,
        ))
        .into_response();
    };
    let (repository, scope) = if principal.can_own_resources() {
        let owner = principal.id.to_string();
        (repository.scoped_to(&owner), Some(owner))
    } else {
        (repository.clone(), None)
    };
    match repository.state_counts().await {
        Ok(counts) => Json(batches_summary_json(counts, scope.as_deref(), true)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.public_message()})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_keeps_the_legacy_keys_and_adds_durable_states() {
        let counts = BatchStateCounts {
            planning: 2,
            running: 3,
            completed: 5,
            failed: 1,
            cancelled: 4,
        };
        let report = batches_summary_json(counts, Some("owner-1"), true);
        assert_eq!(report["active_batches"], 3);
        assert_eq!(report["completed_batches"], 5);
        assert_eq!(report["queued_batches"], 2);
        assert_eq!(report["failed_batches"], 1);
        assert_eq!(report["cancelled_batches"], 4);
        assert_eq!(report["total_batches"], 15);
        assert_eq!(report["available"], true);
        assert_eq!(report["scope"], "owner-1");
    }

    #[test]
    fn an_unwired_router_marks_its_zeroes_unavailable() {
        let report = batches_summary_json(BatchStateCounts::default(), None, false);
        assert_eq!(report["active_batches"], 0);
        assert_eq!(report["available"], false);
        assert_eq!(report["scope"], Value::Null);
    }

    #[test]
    fn unknown_persisted_states_are_errors_not_silent_zeroes() {
        let mut counts = BatchStateCounts::default();
        assert!(counts.add_state("running", 2).is_ok());
        assert!(counts.add_state("exploded", 1).is_err());
        assert_eq!(counts.running, 2);
        assert_eq!(counts.total(), 2);
    }

    /// DB-backed proof that the route reports the durable rows, and that the
    /// same rows are reported after the engine is dropped and reopened against
    /// the same isolated database (a gateway restart).
    #[tokio::test]
    async fn durable_batch_counts_match_rows_before_and_after_restart() {
        use axum::body::Body;
        use axum::http::Request;
        use phoenix_security::identity::{Principal, RbacPolicy, Role, UserId};
        use phoenix_storage_surrealdb::{SurrealConfig, SurrealEngine, SurrealRepositories};
        use std::collections::BTreeSet;
        use tower::ServiceExt;

        let config = SurrealConfig::isolated_for_tests()
            .expect("the isolated SurrealDB test store is configured");
        let principal = Principal::user(UserId::new(), "fleet@test", BTreeSet::from([Role::Owner]));
        let owner = principal.id.to_string();
        let query = |router: Router| {
            let principal = principal.clone();
            async move {
                let response = router
                    .layer(Extension(principal))
                    .oneshot(
                        Request::builder()
                            .uri("/batches/summary")
                            .body(Body::empty())
                            .expect("the request builds"),
                    )
                    .await
                    .expect("the router answers");
                assert_eq!(response.status(), StatusCode::OK);
                let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .expect("the body reads");
                serde_json::from_slice::<Value>(&body).expect("the body is JSON")
            }
        };

        let before = {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("the isolated engine opens");
            let repositories = SurrealRepositories::from_engine(engine, owner.clone());
            let batches = repositories.batches.clone();
            let planning = batches
                .create(None, &["plan one".into()], None)
                .await
                .expect("a planning batch is created");
            let running = batches
                .create(None, &["run one".into()], None)
                .await
                .expect("a running batch is created");
            assert!(batches
                .set_state(&running.id, "running", Some("worker-1"))
                .await
                .expect("the running state persists"));
            let completed = batches
                .create(None, &["finish one".into()], None)
                .await
                .expect("a completed batch is created");
            // A batch cannot be completed while its task is open; completing
            // the task is what moves the batch to `completed`.
            let completed_task = batches
                .tasks(&completed.id, 10)
                .await
                .expect("the completed batch's task is read")
                .remove(0);
            assert!(batches
                .finish_task(&completed_task.id, &completed.id, "done", false, None)
                .await
                .expect("the completed state persists"));
            let failed = batches
                .create(None, &["fail one".into()], None)
                .await
                .expect("a failed batch is created");
            assert!(batches
                .set_state(&failed.id, "failed", None)
                .await
                .expect("the failed state persists"));
            let cancelled = batches
                .create(None, &["cancel one".into()], None)
                .await
                .expect("a cancelled batch is created");
            assert!(batches
                .set_state(&cancelled.id, "cancelled", None)
                .await
                .expect("the cancelled state persists"));
            assert_eq!(planning.state, "planning");

            let counts = batches.state_counts().await.expect("counts are durable");
            assert_eq!(counts.planning, 1);
            assert_eq!(counts.running, 1);
            assert_eq!(counts.completed, 1);
            assert_eq!(counts.failed, 1);
            assert_eq!(counts.cancelled, 1);
            assert_eq!(counts.total(), 5);

            let summary = query(create_router_with_batches(
                batches.clone(),
                Arc::new(RbacPolicy::default_policy()),
            ))
            .await;
            assert_eq!(summary["active_batches"], 1);
            assert_eq!(summary["completed_batches"], 1);
            assert_eq!(summary["queued_batches"], 1);
            assert_eq!(summary["failed_batches"], 1);
            assert_eq!(summary["cancelled_batches"], 1);
            assert_eq!(summary["total_batches"], 5);
            assert_eq!(summary["available"], true);
            assert_eq!(summary["scope"], principal.id.to_string());
            counts
        };

        // Restart: drop the engine and every repository handle, reopen the
        // same isolated database, and report again from durable rows only.
        let after = {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("the isolated engine reopens");
            let repositories = SurrealRepositories::from_engine(engine, owner.clone());
            let batches = repositories.batches.clone();
            let counts = batches
                .state_counts()
                .await
                .expect("counts survive the restart");
            let summary = query(create_router_with_batches(
                batches,
                Arc::new(RbacPolicy::default_policy()),
            ))
            .await;
            assert_eq!(summary["active_batches"], 1);
            assert_eq!(summary["completed_batches"], 1);
            assert_eq!(summary["queued_batches"], 1);
            assert_eq!(summary["failed_batches"], 1);
            assert_eq!(summary["cancelled_batches"], 1);
            assert_eq!(summary["total_batches"], 5);
            counts
        };
        assert_eq!(before, after);
    }
}
