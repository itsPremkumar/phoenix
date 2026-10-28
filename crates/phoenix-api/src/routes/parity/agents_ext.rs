//! Agent definitions: the CRUD surface behind `/api/agents`.
//!
//! Phoenix served `GET /api/agents` (the live catalog). The frontend also creates,
//! edits, deletes and validates agent definitions, and reads one by name.
//!
//! Definitions live in the capability ledger, one record per agent name, so a
//! definition cannot be duplicated and every edit is versioned and journalled. The
//! **live** catalog stays where it is: creating a definition here records intent and
//! does not spawn or restart an agent. `GET /api/agents/{name}` falls back to the live
//! catalog when no definition exists, so the UI can always resolve a name it saw in the
//! list.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate_with_state, not_found, ok,
    record_json, required_str,
};
use crate::AppState;

const DEFINITION: &str = "agent_definition";

/// The agent routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/agents/check", get(check_definitions))
        .route("/api/agents", post(create_definition))
        .route(
            "/api/agents/{name}",
            get(get_definition).put(update_definition).delete(delete_definition),
        )
}

fn validate_name(name: &str) -> Result<(), Response> {
    if name.is_empty() || name.len() > 64 {
        return Err(bad("`name` must be 1-64 characters"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(bad(
            "`name` may contain letters, digits, dashes, underscores and dots only",
        ));
    }
    Ok(())
}

async fn check_definitions(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let definitions = match ledger.list(DEFINITION, None, 200).await {
        Ok(definitions) => definitions,
        Err(error) => return map_error(error),
    };
    let mut problems = Vec::new();
    for record in &definitions {
        if let Err(response) = validate_name(&record.record_id) {
            let _ = response;
            problems.push(json!({
                "agent": record.record_id,
                "problem": "invalid name for an agent definition",
            }));
        }
        if record.body.get("prompt").and_then(Value::as_str).unwrap_or("").trim().is_empty() {
            problems.push(json!({
                "agent": record.record_id,
                "problem": "definition has no prompt",
            }));
        }
    }
    ok(json!({
        "definitions": definitions.len(),
        "problems": problems,
        "problem_count": problems.len(),
        "ok": problems.is_empty(),
    }))
}

async fn create_definition(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    if let Err(response) = validate_name(&name) {
        return response;
    }
    if let Ok(Some(_)) = ledger.get(DEFINITION, &name).await {
        return conflict(format!("agent definition `{name}` already exists"));
    }
    let prompt = match required_str(&body, "prompt") {
        Ok(prompt) => prompt,
        Err(response) => return response,
    };
    let record = json!({
        "name": name,
        "prompt": prompt,
        "model": body.get("model").cloned().unwrap_or(Value::Null),
        "tools": body.get("tools").cloned().unwrap_or_else(|| json!([])),
        "description": body.get("description").cloned().unwrap_or(Value::Null),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(DEFINITION, &name, "defined", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, DEFINITION, &name, "agent_defined", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn get_definition(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(DEFINITION, &name).await {
        Ok(Some(record)) => ok(record_json(&record)),
        Ok(None) => ok(json!({
            "name": name,
            "definition": Value::Null,
            "source": "not in the definition ledger; the live catalog is served by GET /api/agents",
        })),
        Err(error) => map_error(error),
    }
}

async fn update_definition(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, DEFINITION, &name).await {
        return response;
    }
    match mutate_with_state(&ledger, DEFINITION, &name, Some("defined"), |current| {
        for key in ["prompt", "model", "tools", "description"] {
            if let Some(value) = body.get(key) {
                current[key] = value.clone();
            }
        }
        current["updated_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, DEFINITION, &name, "agent_updated", json!({})).await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn delete_definition(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.delete(DEFINITION, &name).await {
        Ok(true) => {
            let _ = journal(&ledger, DEFINITION, &name, "agent_deleted", json!({})).await;
            ok(json!({"name": name, "deleted": true}))
        }
        Ok(false) => not_found(format!("agent definition `{name}`")),
        Err(error) => map_error(error),
    }
}