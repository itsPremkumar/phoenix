//! The runtime invariants.
//!
//! The invariants are the checks that must hold for the runtime to be sound. They are
//! run on demand and they fail loudly: a broken invariant is reported as a failure and
//! the endpoint answers with a service-unavailable, because a runtime that has quietly
//! broken a promise is worse than one that says it is broken.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_core::invariants::{InvariantCheck, InvariantRegistry};
use serde_json::json;

use crate::AppState;

/// The invariant routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/invariants", get(run_invariants))
}

/// Build the registry of the runtime's checks.
fn registry(state: &AppState) -> InvariantRegistry {
    let mut registry = InvariantRegistry::new();

    // The failure taxonomy has to be complete: a class with no rule cannot be acted on.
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

    // A migration is identified by its name, so two migrations with one name would
    // mean the second never ran.
    registry.register(InvariantCheck::new(
        "storage.migrations.distinct",
        "every migration has its own name",
        || {
            let names = phoenix_storage::store::migration_names();
            let mut seen = std::collections::BTreeSet::new();
            let mut duplicated = Vec::new();
            for name in names {
                if !seen.insert(name) {
                    duplicated.push(name.to_string());
                }
            }
            if duplicated.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "the migrations {} share a name",
                    duplicated.join(", ")
                ))
            }
        },
    ));

    // Two tools with one name would make the registry's choice of which one to run
    // depend on the order they were registered in. The names are taken now, because a
    // check outlives the request that asked for it.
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

/// Run the invariants.
async fn run_invariants(State(state): State<AppState>) -> Response {
    let report = registry(&state).check_all();
    let status = if report.healthy {
        StatusCode::OK
    } else {
        // The failure is loud on purpose: the caller asked whether the runtime is
        // sound and the answer is that it is not.
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(json!({"data": report.to_json()}))).into_response()
}
