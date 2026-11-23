use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_core::invariants::{InvariantCheck, InvariantRegistry};
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/invariants", get(run_invariants))
}

fn registry(state: &AppState) -> InvariantRegistry {
    let mut registry = InvariantRegistry::new();

    registry.register(InvariantCheck::new(
        "core.failure.taxonomy",
        "every failure class has a rule and a name that reads back",
        || {
            let mut broken = Vec::new();
            for class in phoenix_core::NodeFailureClass::all() {
                if class.rule().trim().is_empty() {
                    broken.push(format!("{} has no rule", class.as_str()));
                }
                if phoenix_core::NodeFailureClass::parse(class.as_str()).is_none() {
                    broken.push(format!("{} does not read back", class.as_str()));
                }
            }
            if broken.is_empty() {
                Ok(())
            } else {
                Err(broken.join("; "))
            }
        },
    ));

    let tool_names: Vec<String> = state
        .tools
        .specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    registry.register(InvariantCheck::new(
        "tools.registry.distinct",
        "every tool has its own name",
        move || {
            let mut seen = std::collections::BTreeSet::new();
            let mut duplicated = Vec::new();
            for name in &tool_names {
                if !seen.insert(name.clone()) {
                    duplicated.push(name.clone());
                }
            }
            if duplicated.is_empty() {
                Ok(())
            } else {
                Err(format!("the tools {} share a name", duplicated.join(", ")))
            }
        },
    ));

    registry
}

async fn run_invariants(State(state): State<AppState>) -> Response {
    let mut checks = registry(&state);
    let health = if state.config.database.engine != phoenix_config::DatabaseEngine::Surreal {
        Err("the runtime requires SurrealDB; there is no SQLite fallback".to_string())
    } else {
        state
            .database_health()
            .await
            .map_err(|error| error.public_message().to_string())
    };
    checks.register(InvariantCheck::new(
        "storage.primary.ready",
        "the selected SurrealDB database answers and has its engine marker",
        move || health.clone(),
    ));
    let report = checks.check_all();
    let status = if report.healthy {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(json!({"data": report.to_json()}))).into_response()
}
