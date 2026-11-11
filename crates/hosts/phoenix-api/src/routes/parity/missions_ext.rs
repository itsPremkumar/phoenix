//! Mission detail and lifecycle.
//!
//! `parity::surfaces` owns mission creation and listing (`/api/missions`). This module
//! is the rest of the resource: one durable record per mission, holding its threads,
//! artifacts, observations and acceptance criteria, with a guarded state machine and a
//! journal of every transition.
//!
//! State machine: `planned -> active -> completed`, with `blocked` reachable from
//! `active` and back, and `cancelled` reachable from any non-terminal state. Terminal
//! states are final: a completed mission cannot be reopened by a second call.
//!
//! Acceptance is explicit: a mission reports `ready` only when every criterion it
//! declares is marked met, and the criteria themselves are versioned through the same
//! optimistic write as the rest of the record.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;

use super::{
    bad, conflict, journal, ledger_for, limit_from, load, map_error, mutate_with_state, ok,
    record_json, record_with_events_json, required_str, transition,
};
use crate::AppState;

/// Same collection `parity::surfaces` creates missions in - one resource, one store.
const MISSIONS: &str = "mission";

/// The mission routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/missions/{mission_id}", get(get_mission))
        .route(
            "/api/missions/{mission_id}/transition",
            post(transition_mission),
        )
        .route("/api/missions/{mission_id}/threads", post(attach_thread))
        .route(
            "/api/missions/{mission_id}/artifacts",
            post(attach_artifact),
        )
        .route(
            "/api/missions/{mission_id}/observations",
            post(add_observation),
        )
        .route(
            "/api/missions/{mission_id}/acceptance",
            get(get_acceptance).post(set_acceptance),
        )
        .route("/api/missions/{mission_id}/events", get(get_events))
        .route("/api/missions/{mission_id}/events/history", get(get_events))
}

fn array_mut<'a>(body: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    if !body.get(key).map(Value::is_array).unwrap_or(false) {
        body[key] = Value::Array(Vec::new());
    }
    body[key].as_array_mut().expect("array is ensured above")
}

fn acceptance_ready(body: &Value) -> bool {
    body.get("acceptance")
        .and_then(|acceptance| acceptance.get("criteria"))
        .and_then(Value::as_array)
        .map(|criteria| {
            !criteria.is_empty()
                && criteria
                    .iter()
                    .all(|criterion| criterion.get("met").and_then(Value::as_bool) == Some(true))
        })
        .unwrap_or(false)
}

async fn get_mission(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, MISSIONS, &mission_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let events = ledger.events(MISSIONS, &mission_id, 0, 200).await;
    let mut value = record_json(&record);
    value["acceptance_ready"] = json!(acceptance_ready(&record.body));
    value["threads"] = json!(record
        .body
        .get("threads")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    value["artifacts"] = json!(record
        .body
        .get("artifacts")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    value["observations"] = json!(record
        .body
        .get("observations")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    if let Ok(events) = events {
        value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
    }
    ok(value)
}

async fn transition_mission(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let to = match required_str(&body, "to") {
        Ok(to) => to,
        Err(response) => return response,
    };
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let allowed: &[&str] = match to.as_str() {
        "active" => &["planned", "blocked", "active"],
        "blocked" => &["active"],
        "completed" => &["active"],
        "cancelled" => &["planned", "active", "blocked"],
        other => return bad(format!("`{other}` is not a mission state")),
    };
    if to == "completed" {
        let record = match load(&ledger, MISSIONS, &mission_id).await {
            Ok(record) => record,
            Err(response) => return response,
        };
        if !acceptance_ready(&record.body) {
            return conflict(
                "every acceptance criterion must be met before the mission can complete",
            );
        }
    }
    match transition(
        &ledger,
        MISSIONS,
        &mission_id,
        allowed,
        &to,
        "mission_transition",
        |current| {
            current["last_transition"] = json!({
                "to": to,
                "reason": reason,
                "at": crate::routes::iso_now(),
            });
            Ok(())
        },
    )
    .await
    {
        Ok(result) => ok(record_with_events_json(&result)),
        Err(response) => response,
    }
}

async fn attach_thread(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let thread_id = match required_str(&body, "thread_id") {
        Ok(thread_id) => thread_id,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, MISSIONS, &mission_id).await {
        return response;
    }
    match mutate_with_state(&ledger, MISSIONS, &mission_id, None, |current| {
        let threads = array_mut(current, "threads");
        if !threads
            .iter()
            .any(|value| value.as_str() == Some(thread_id.as_str()))
        {
            threads.push(json!(thread_id));
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                MISSIONS,
                &mission_id,
                "thread_attached",
                json!({"thread_id": thread_id}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn attach_artifact(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if body.get("artifact").is_none() && body.get("path").is_none() {
        return bad("`artifact` or `path` is required");
    }
    if let Err(response) = load(&ledger, MISSIONS, &mission_id).await {
        return response;
    }
    let artifact = body
        .get("artifact")
        .cloned()
        .unwrap_or_else(|| json!({"path": body["path"]}));
    match mutate_with_state(&ledger, MISSIONS, &mission_id, None, |current| {
        array_mut(current, "artifacts").push(json!({
            "artifact": artifact,
            "at": crate::routes::iso_now(),
        }));
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                MISSIONS,
                &mission_id,
                "artifact_attached",
                json!({}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn add_observation(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let note = match required_str(&body, "note") {
        Ok(note) => note,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, MISSIONS, &mission_id).await {
        return response;
    }
    match mutate_with_state(&ledger, MISSIONS, &mission_id, None, |current| {
        array_mut(current, "observations").push(json!({
            "note": note,
            "source": body.get("source").cloned().unwrap_or(Value::Null),
            "at": crate::routes::iso_now(),
        }));
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                MISSIONS,
                &mission_id,
                "observation_added",
                json!({}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn get_acceptance(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, MISSIONS, &mission_id).await {
        Ok(record) => ok(json!({
            "mission_id": mission_id,
            "acceptance": record.body.get("acceptance").cloned().unwrap_or(Value::Null),
            "ready": acceptance_ready(&record.body),
        })),
        Err(response) => response,
    }
}

async fn set_acceptance(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let criteria = match body.get("criteria").and_then(Value::as_array) {
        Some(criteria) if !criteria.is_empty() => criteria.clone(),
        Some(_) => return bad("`criteria` must not be empty"),
        None => return bad("`criteria` is required"),
    };
    let normalised: Vec<Value> = criteria
        .into_iter()
        .map(|criterion| match criterion {
            Value::String(text) => json!({"text": text, "met": false}),
            Value::Object(mut object) => {
                if !object.contains_key("met") {
                    object.insert("met".to_owned(), Value::Bool(false));
                }
                Value::Object(object)
            }
            _ => json!({"text": criterion.to_string(), "met": false}),
        })
        .collect();
    if let Err(response) = load(&ledger, MISSIONS, &mission_id).await {
        return response;
    }
    match mutate_with_state(&ledger, MISSIONS, &mission_id, None, |current| {
        current["acceptance"] = json!({
            "criteria": normalised,
            "updated_at": crate::routes::iso_now(),
        });
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, MISSIONS, &mission_id, "acceptance_set", json!({})).await;
            ok(json!({
                "mission_id": mission_id,
                "acceptance": record.body.get("acceptance").cloned().unwrap_or(Value::Null),
                "ready": acceptance_ready(&record.body),
            }))
        }
        Err(response) => response,
    }
}

async fn get_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(mission_id): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, MISSIONS, &mission_id).await {
        return response;
    }
    let after = params
        .get("after_seq")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let limit = limit_from(params.get("limit").map(String::as_str));
    match ledger.events(MISSIONS, &mission_id, after, limit).await {
        Ok(events) => ok(json!({
            "mission_id": mission_id,
            "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
    }
}
