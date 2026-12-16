use std::sync::Arc;

use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::json;

use crate::service::EvolutionService;

/// Bound number of experiment rows scanned for the summary surface.
const SUMMARY_EXPERIMENT_LIMIT: usize = 200;

#[derive(Clone)]
pub struct EvolutionRouterState {
    pub service: Arc<EvolutionService>,
}

/// Router for hosts that can supply a real evolution service.
pub fn create_router_with_service(service: Arc<EvolutionService>) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/generations/summary", get(get_generations_summary))
        .with_state(EvolutionRouterState { service })
}

/// Backwards-compatible unbound router. The plugin route is only honest about
/// generations once a service is bound; a stubbed zero would be fabricated
/// data, so it returns 501 with the exact reason instead.
pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/generations/summary", get(unbound_generations_summary))
}

async fn unbound_generations_summary() -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "detail": "no evolution service is bound to this plugin router; \
                       register create_router_with_service(service) to expose real generation counts"
        })),
    )
        .into_response()
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.evolution.core",
        "version": env!("CARGO_PKG_VERSION")
    }))
    .into_response()
}

async fn get_generations_summary(State(state): State<EvolutionRouterState>) -> Response {
    match state.service.generations_summary(SUMMARY_EXPERIMENT_LIMIT).await {
        Ok(summary) => Json(json!({
            "active_candidates": summary.active_candidates,
            "promoted_variants": summary.promoted_variants,
            "running_jobs": summary.running_jobs,
            "max_concurrent_jobs": summary.max_concurrent_jobs,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({
                "detail": format!("the evolution registry could not be read: {error}")
            })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::candidate::{Candidate, CandidateState};
    use crate::config::{EvolutionConfig, EvolutionTarget, TargetKind};
    use crate::registry::CandidateRegistry;
    use phoenix_storage_surrealdb::SurrealRepositories;

    #[tokio::test]
    async fn unbound_generations_summary_is_an_explicit_501() {
        let response = unbound_generations_summary().await;
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    }

    #[tokio::test]
    async fn bound_generations_summary_returns_real_registry_values() {
        let repositories = SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .expect("the isolated external test store opens");
        let registry = CandidateRegistry::new(Arc::new(repositories.store_for_owner(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )));
        let target = EvolutionTarget::new(TargetKind::Prompt, "route");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-1",
            "exp-1",
            0,
            TargetKind::Prompt,
            "route",
            "a body",
        );
        candidate.state = CandidateState::Approved;
        registry.store_candidate(&candidate).await.unwrap();
        let service = Arc::new(EvolutionService::new(
            registry,
            EvolutionConfig::default(),
            None,
        ));
        let _router = create_router_with_service(service.clone());
        let response = get_generations_summary(State(EvolutionRouterState { service })).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["active_candidates"], 1);
        assert_eq!(value["promoted_variants"], 0);
        assert_eq!(value["max_concurrent_jobs"], 1);
    }
}
