//! Apex session detail: events, explicit state change, deletion.
//!
//! `routes/apex.rs` owns session creation, listing, dispatch, cycle, steer, replan and
//! acceptance - all on the `apex_session` collection. These three routes complete the
//! resource without a second store: they read and write **the same collection**, so a
//! session created by the operator's cycle flow is the one deleted here.
//!
//! State changes are guarded against Alpha's state vocabulary and the journal records
//! every one, so a state left behind by a crashed dispatcher is visible in
//! `/events` rather than silently overwritten.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;

use super::{
    bad, conflict, journal, ledger_for, load, map_error, mutate_with_state, not_found, ok,
    record_json, required_str,
};
use crate::AppState;

/// The collection `routes/apex.rs` writes.
const SESSIONS: &str = "apex_session";

/// States an Apex session may hold.
const STATES: [&str; 7] = [
    "idle",
    "active",
    "paused",
    "blocked",
    "completed",
    "failed",
    "cancelled",
];

/// The apex tail routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/apex/sessions/{session_id}", delete(delete_session))
        .route(
            "/api/apex/sessions/{session_id}/events",
            get(session_events),
        )
        .route(
            "/api/apex/sessions/{session_id}/state",
            post(set_session_state),
        )
}

async fn delete_session(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, SESSIONS, &session_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(record.state.as_str(), "active" | "paused") {
        return conflict(format!(
            "session `{session_id}` is `{}`; stop or cancel it before deleting",
            record.state
        ));
    }
    match ledger.delete(SESSIONS, &session_id).await {
        Ok(true) => ok(json!({"session_id": session_id, "deleted": true, "state": record.state})),
        Ok(false) => not_found(format!("apex session `{session_id}`")),
        Err(error) => map_error(error),
    }
}

async fn session_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, SESSIONS, &session_id).await {
        return response;
    }
    match ledger.events(SESSIONS, &session_id, 0, 500).await {
        Ok(events) => ok(json!({
            "session_id": session_id,
            "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
    }
}

async fn set_session_state(
    State(state): State<AppState>,
    principal: Principal,
    Path(session_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let next = match required_str(&body, "state") {
        Ok(next) => next,
        Err(response) => return response,
    };
    if !STATES.contains(&next.as_str()) {
        return bad(format!("`state` must be one of {}", STATES.join(", ")));
    }
    let record = match load(&ledger, SESSIONS, &session_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == next {
        return ok(json!({"session_id": session_id, "state": next, "changed": false}));
    }
    if matches!(record.state.as_str(), "completed" | "failed" | "cancelled") {
        return conflict(format!(
            "session `{session_id}` is terminal (`{}`); its state cannot change",
            record.state
        ));
    }
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let previous = record.state.clone();
    match mutate_with_state(&ledger, SESSIONS, &session_id, Some(&next), |current| {
        current["state_changed_at"] = json!(crate::routes::iso_now());
        current["state_reason"] = json!(reason);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                SESSIONS,
                &session_id,
                "state_changed",
                json!({"from": previous, "to": next, "reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}
