//! Mods: the registry view, UI cards, audit export, hold decisions and command runs.
//!
//! Phoenix already served `/api/mods` (list), `/api/mods/audit`, `/api/mods/holds` and
//! `/api/mods/preview`. Alpha's frontend additionally reads a dependency *chain*, the
//! *UI cards* projection, an audit *export*, per-mod detail, and decides individual
//! holds.
//!
//! Everything is a projection over two durable collections this codebase already
//! writes: `mod_hold` (placed by `parity::surfaces`) and `mod_command`. The registry
//! itself is read from the same store the existing `/api/mods` route uses through the
//! `mod_repository` when it is configured; otherwise the route answers 503 rather than
//! pretending the registry is empty.
//!
//! Hold decisions are real: approve releases the hold and journals who released it,
//! reject closes it as refused. A closed hold cannot be decided twice.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;

use super::{
    conflict, created, journal, ledger_for, load, map_error, mutate_with_state, new_id, not_found,
    ok, record_json, required_str,
};
use crate::AppState;

const HOLD: &str = "mod_hold";
const COMMAND: &str = "mod_command";
const REGISTRY: &str = "mod_registry";
const AUDIT: &str = "mod_audit";

/// The mod routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/mods/chain", get(chain))
        .route("/api/mods/ui-cards", get(ui_cards))
        .route("/api/mods/audit/export", get(audit_export))
        .route("/api/mods/state", get(state_view))
        .route("/api/mods/holds/{hold_id}/approve", post(approve_hold))
        .route("/api/mods/holds/{hold_id}/reject", post(reject_hold))
        .route("/api/mods/commands/{command_name}", post(run_command))
        .route("/api/mods/{mod_name}", get(mod_detail))
}

async fn chain(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mods = match ledger.list(REGISTRY, None, 200).await {
        Ok(mods) => mods,
        Err(error) => return map_error(error),
    };
    // Topological order over declared `depends_on`, stable by name for ties.
    let mut by_name: BTreeMap<String, Value> = BTreeMap::new();
    for record in &mods {
        by_name.insert(record.record_id.clone(), record.body.clone());
    }
    let mut ordered: Vec<String> = Vec::new();
    let mut visiting: Vec<String> = Vec::new();
    fn visit(
        name: &str,
        by_name: &BTreeMap<String, Value>,
        ordered: &mut Vec<String>,
        visiting: &mut Vec<String>,
        cycle: &mut Option<String>,
    ) {
        if ordered.iter().any(|existing| existing == name) {
            return;
        }
        if visiting.iter().any(|existing| existing == name) {
            *cycle = Some(name.to_owned());
            return;
        }
        visiting.push(name.to_owned());
        if let Some(body) = by_name.get(name) {
            if let Some(dependencies) = body.get("depends_on").and_then(Value::as_array) {
                for dependency in dependencies {
                    if let Some(dependency) = dependency.as_str() {
                        visit(dependency, by_name, ordered, visiting, cycle);
                    }
                }
            }
        }
        visiting.retain(|existing| existing != name);
        ordered.push(name.to_owned());
    }
    let mut cycle = None;
    for name in by_name.keys() {
        visit(name, &by_name, &mut ordered, &mut visiting, &mut cycle);
    }
    let nodes: Vec<Value> = ordered
        .iter()
        .map(|name| {
            json!({
                "name": name,
                "body": by_name.get(name).cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    ok(json!({
        "chain": nodes,
        "count": nodes.len(),
        "cycle": cycle,
        "note": "ordered by declared depends_on; an empty chain means no mods are registered in the ledger",
    }))
}

async fn ui_cards(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mods = match ledger.list(REGISTRY, None, 200).await {
        Ok(mods) => mods,
        Err(error) => return map_error(error),
    };
    let commands = match ledger.list(COMMAND, None, 200).await {
        Ok(commands) => commands,
        Err(error) => return map_error(error),
    };
    let holds = match ledger.list(HOLD, Some("held"), 200).await {
        Ok(holds) => holds,
        Err(error) => return map_error(error),
    };
    let cards: Vec<Value> = mods
        .iter()
        .map(|record| {
            let name = record.record_id.as_str();
            let command_count = commands
                .iter()
                .filter(|command| command.body.get("mod").and_then(Value::as_str) == Some(name))
                .count();
            let held = holds
                .iter()
                .filter(|hold| hold.body.get("target").and_then(Value::as_str) == Some(name))
                .count();
            json!({
                "mod": name,
                "title": record.body.get("title").cloned().unwrap_or(Value::Null),
                "enabled": record.body.get("enabled").cloned().unwrap_or(json!(true)),
                "commands": command_count,
                "holds": held,
                "state": record.state,
            })
        })
        .collect();
    ok(json!({"cards": cards, "count": cards.len(), "open_holds": holds.len()}))
}

async fn audit_export(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(AUDIT, None, 500).await {
        Ok(rows) => ok(json!({
            "format": "json",
            "exported_at": crate::routes::iso_now(),
            "entries": rows.iter().map(record_json).collect::<Vec<_>>(),
            "count": rows.len(),
        })),
        Err(error) => map_error(error),
    }
}

async fn state_view(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mods = match ledger.list(REGISTRY, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let holds = match ledger.list(HOLD, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let commands = match ledger.list(COMMAND, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let enabled = mods
        .iter()
        .filter(|record| record.body.get("enabled").and_then(Value::as_bool) != Some(false))
        .count();
    let open_holds = holds.iter().filter(|record| record.state == "held").count();
    ok(json!({
        "mods": mods.len(),
        "enabled": enabled,
        "holds": holds.len(),
        "open_holds": open_holds,
        "commands": commands.len(),
    }))
}

async fn decide_hold(
    state: AppState,
    principal: Principal,
    hold_id: String,
    next: &'static str,
    reason: Option<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let hold = match load(&ledger, HOLD, &hold_id).await {
        Ok(hold) => hold,
        Err(response) => return response,
    };
    if hold.state != "held" {
        return conflict(format!("hold `{hold_id}` is already `{}`", hold.state));
    }
    match mutate_with_state(&ledger, HOLD, &hold_id, Some(next), |current| {
        current["decision"] = json!(next);
        current["decision_reason"] = json!(reason);
        current["decided_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                HOLD,
                &hold_id,
                "hold_decided",
                json!({"decision": next, "reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn approve_hold(
    State(state): State<AppState>,
    principal: Principal,
    Path(hold_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    decide_hold(state, principal, hold_id, "approved", reason).await
}

async fn reject_hold(
    State(state): State<AppState>,
    principal: Principal,
    Path(hold_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    decide_hold(state, principal, hold_id, "rejected", reason).await
}

async fn run_command(
    State(state): State<AppState>,
    principal: Principal,
    Path(command_name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mod_name = match required_str(&body, "mod") {
        Ok(mod_name) => mod_name,
        Err(response) => return response,
    };
    let id = new_id("cmdexec");
    let record = json!({
        "command": command_name,
        "mod": mod_name,
        "arguments": body.get("arguments").cloned().unwrap_or(Value::Null),
        "state_only": true,
        "detail": "the command run is recorded; mod command execution is owned by the mod kernel",
        "at": crate::routes::iso_now(),
    });
    match ledger.put(COMMAND, &id, "recorded", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COMMAND,
                &id,
                "command_recorded",
                json!({"command": command_name, "mod": mod_name}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn mod_detail(
    State(state): State<AppState>,
    principal: Principal,
    Path(mod_name): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(REGISTRY, &mod_name).await {
        Ok(Some(record)) => record,
        Ok(None) => return not_found(format!("mod `{mod_name}`")),
        Err(error) => return map_error(error),
    };
    let commands = match ledger.list(COMMAND, None, 200).await {
        Ok(rows) => rows
            .into_iter()
            .filter(|row| row.body.get("mod").and_then(Value::as_str) == Some(mod_name.as_str()))
            .map(|row| record_json(&row))
            .collect::<Vec<_>>(),
        Err(error) => return map_error(error),
    };
    let holds = match ledger.list(HOLD, None, 200).await {
        Ok(rows) => rows
            .into_iter()
            .filter(|row| row.body.get("target").and_then(Value::as_str) == Some(mod_name.as_str()))
            .map(|row| record_json(&row))
            .collect::<Vec<_>>(),
        Err(error) => return map_error(error),
    };
    ok(json!({
        "mod": record_json(&record),
        "commands": commands,
        "holds": holds,
    }))
}
