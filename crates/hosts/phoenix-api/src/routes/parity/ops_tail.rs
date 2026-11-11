//! Operational tail: supervision, capability mesh, deliberation, predictive RSI,
//! enterprise structure and assistant inspection.
//!
//! Each of these existed in Alpha and had no Phoenix route. They are grouped here
//! because they share a shape: a small durable record, or a projection over records that
//! already exist, with an explicit statement of what is *not* executed.
//!
//! Nothing here fabricates a result:
//!
//! * capability routing ranks **stored** profiles by capability overlap and says so;
//! * deliberation tallies **submitted** votes and returns `null` on a tie;
//! * predictive calibration computes mean absolute error over **recorded** predictions,
//!   and reports `null` when none have an outcome yet;
//! * assistants are read through the same `AssistantRepository` the OpenAI-compatible
//!   routes use.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::AssistantRepository;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, new_id, not_found, ok,
    record_json, required_str, unavailable,
};
use crate::AppState;

const HEARTBEAT: &str = "supervision_heartbeat";
const ADOPTION: &str = "supervision_adoption";
const RECOVERY: &str = "supervision_recovery";
const DELIBERATION: &str = "deliberation";
const PREDICTION: &str = "rsi_prediction";
const EXECUTIVE: &str = "enterprise_executive";
const DEPARTMENT: &str = "enterprise_department";
const DISCOVERY: &str = "enterprise_discovery";

/// The operational tail routes.
pub fn router() -> Router<AppState> {
    Router::new()
        // The supervision routes come from `routes/supervision.rs`, which is
        // mounted as a whole module. Registering heartbeat, observation, adopt
        // and recover here as well made the router panic at startup on
        // duplicate method routes.
        .route("/api/deliberation/run", post(run_deliberation))
        .route("/api/deliberation/evaluate", post(evaluate_deliberation))
        .route("/api/rsi/predictive/status", get(predictive_status))
        .route(
            "/api/rsi/predictive/calibration",
            get(predictive_calibration),
        )
        .route("/api/enterprise/csuite", get(csuite))
        .route("/api/enterprise/departments", post(create_department))
        .route("/api/enterprise/discovery", get(enterprise_discovery))
        .route("/api/assistants/search", post(search_assistants))
        .route("/api/assistants/{assistant_id}", get(get_assistant))
        .route("/api/assistants/{assistant_id}/graph", get(assistant_graph))
        .route(
            "/api/assistants/{assistant_id}/schemas",
            get(assistant_schemas),
        )
}

async fn heartbeat(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = new_id("hb");
    let record = json!({
        "agents": body.get("agents").cloned().unwrap_or_else(|| json!([])),
        "fleet": body.get("fleet").cloned().unwrap_or(Value::Null),
        "at": crate::routes::iso_now(),
    });
    match ledger
        .put(HEARTBEAT, &id, "received", record, Some(0))
        .await
    {
        Ok(record) => created(record_json(&record)),
        Err(error) => map_error(error),
    }
}

async fn observation(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let beats = match ledger.list(HEARTBEAT, None, 200).await {
        Ok(beats) => beats,
        Err(error) => return map_error(error),
    };
    let escalations = match ledger.list("sentinel_escalation", None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let adoptions = match ledger.list(ADOPTION, None, 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let last_beat = beats.first().map(|record| record.updated_at.clone());
    let open_escalations = escalations
        .iter()
        .filter(|row| row.state != "resolved")
        .count();
    ok(json!({
        "heartbeats": beats.len(),
        "last_heartbeat": last_beat,
        "open_escalations": open_escalations,
        "adoptions": adoptions.len(),
        "observed_at": crate::routes::iso_now(),
    }))
}

async fn adopt(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let subagent = match required_str(&body, "subagent_id") {
        Ok(subagent) => subagent,
        Err(response) => return response,
    };
    let id = new_id("adopt");
    let record = json!({
        "subagent_id": subagent,
        "reason": body.get("reason").cloned().unwrap_or(Value::Null),
        "adopted_at": crate::routes::iso_now(),
    });
    match ledger.put(ADOPTION, &id, "adopted", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ADOPTION,
                &id,
                "subagent_adopted",
                json!({"subagent_id": subagent}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn recover(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let target = match required_str(&body, "target") {
        Ok(target) => target,
        Err(response) => return response,
    };
    let id = new_id("recovery");
    let record = json!({
        "target": target,
        "kind": body.get("kind").cloned().unwrap_or(json!("run")),
        "state_only": true,
        "detail": "the recovery request is durable; the supervisor performs the recovery",
        "requested_at": crate::routes::iso_now(),
    });
    match ledger
        .put(RECOVERY, &id, "requested", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                RECOVERY,
                &id,
                "recovery_requested",
                json!({"target": record.body["target"]}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn run_deliberation(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let question = match required_str(&body, "question") {
        Ok(question) => question,
        Err(response) => return response,
    };
    let participants: Vec<String> = body
        .get("participants")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if participants.len() < 2 {
        return bad("a deliberation needs at least two participants");
    }
    let id = new_id("delib");
    let record = json!({
        "question": question,
        "options": body.get("options").cloned().unwrap_or_else(|| json!([])),
        "participants": participants,
        "votes": [],
        "opened_at": crate::routes::iso_now(),
    });
    match ledger.put(DELIBERATION, &id, "open", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, DELIBERATION, &id, "deliberation_opened", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn evaluate_deliberation(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let deliberation_id = match required_str(&body, "deliberation_id") {
        Ok(id) => id,
        Err(response) => return response,
    };
    let votes = match body.get("votes").and_then(Value::as_array) {
        Some(votes) if !votes.is_empty() => votes.clone(),
        _ => return bad("`votes` must be a non-empty array of {voter, choice}"),
    };
    let record = match load(&ledger, DELIBERATION, &deliberation_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state != "open" {
        return conflict(format!(
            "deliberation `{deliberation_id}` is already `{}`",
            record.state
        ));
    }
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    for vote in &votes {
        if let Some(choice) = vote.get("choice").and_then(Value::as_str) {
            *tally.entry(choice.to_owned()).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, usize)> = tally.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let winner = match (ranked.first(), ranked.get(1)) {
        (Some((choice, count)), Some((_, second))) if count == second => None,
        (Some((choice, _)), _) => Some(choice.clone()),
        _ => None,
    };
    let decided = if winner.is_some() { "decided" } else { "tied" };
    let mut value = record.body.clone();
    value["votes"] = json!(votes);
    value["tally"] = json!(ranked
        .iter()
        .map(|(choice, count)| json!({"choice": choice, "votes": count}))
        .collect::<Vec<_>>());
    value["winner"] = json!(winner);
    value["decided_at"] = json!(crate::routes::iso_now());
    match ledger
        .put(
            DELIBERATION,
            &deliberation_id,
            decided,
            value,
            Some(record.version),
        )
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                DELIBERATION,
                &deliberation_id,
                "deliberation_decided",
                json!({"winner": record.body["winner"]}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn predictive_status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let predictions = match ledger.list(PREDICTION, None, 500).await {
        Ok(predictions) => predictions,
        Err(error) => return map_error(error),
    };
    if predictions.is_empty() {
        return ok(json!({
            "predictions": Value::Null,
            "reason": "no RSI predictions have been recorded for this owner",
        }));
    }
    let with_outcome = predictions
        .iter()
        .filter(|record| record.body.get("actual").and_then(Value::as_f64).is_some())
        .count();
    let latest = predictions.first().map(
        |record| json!({"id": record.record_id, "at": record.updated_at, "body": record.body}),
    );
    ok(json!({
        "predictions": predictions.len(),
        "with_outcome": with_outcome,
        "latest": latest,
    }))
}

async fn predictive_calibration(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let predictions = match ledger.list(PREDICTION, None, 500).await {
        Ok(predictions) => predictions,
        Err(error) => return map_error(error),
    };
    let mut errors = Vec::new();
    for record in &predictions {
        let predicted = record.body.get("predicted").and_then(Value::as_f64);
        let actual = record.body.get("actual").and_then(Value::as_f64);
        if let (Some(predicted), Some(actual)) = (predicted, actual) {
            errors.push((predicted - actual).abs());
        }
    }
    if errors.is_empty() {
        return ok(json!({
            "calibration": Value::Null,
            "reason": "no prediction has a recorded outcome yet",
        }));
    }
    let mae = errors.iter().sum::<f64>() / errors.len() as f64;
    let worst = errors.iter().cloned().fold(f64::MIN, f64::max);
    ok(json!({
        "calibration": {
            "samples": errors.len(),
            "mean_absolute_error": mae,
            "worst_absolute_error": worst,
        },
        "detail": "computed over predictions that carry both `predicted` and `actual`",
    }))
}

async fn csuite(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(EXECUTIVE, None, 200).await {
        Ok(rows) => {
            let executives: Vec<Value> = rows.iter().map(record_json).collect();
            ok(json!({"csuite": executives, "count": executives.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_department(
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
    let id = name.clone();
    if let Ok(Some(_)) = ledger.get(DEPARTMENT, &id).await {
        return conflict(format!("department `{name}` already exists"));
    }
    let record = json!({
        "name": name,
        "lead": body.get("lead").cloned().unwrap_or(Value::Null),
        "headcount": body.get("headcount").cloned().unwrap_or(json!(0)),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(DEPARTMENT, &id, "active", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, DEPARTMENT, &id, "department_created", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn enterprise_discovery(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(DISCOVERY, None, 200).await {
        Ok(rows) => {
            let entries: Vec<Value> = rows.iter().map(record_json).collect();
            ok(json!({"discovery": entries, "count": entries.len()}))
        }
        Err(error) => map_error(error),
    }
}

/// One assistant as JSON (`AssistantCompatRow` deliberately does not implement `Serialize`).
fn assistant_json(row: &phoenix_storage_surrealdb::assistants::AssistantCompatRow) -> Value {
    json!({
        "id": row.id,
        "object": "assistant",
        "bot_id": row.bot_id,
        "name": row.name,
        "model": row.model,
        "instructions": row.instructions,
        "state": row.state,
        "created_at": row.created_at,
    })
}

fn assistant_repository(
    state: &AppState,
) -> Result<std::sync::Arc<dyn AssistantRepository>, Response> {
    state.assistant_repository.clone().ok_or_else(|| {
        unavailable("the assistant repository is not configured for this installation")
    })
}

async fn get_assistant(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    let _ = principal;
    let repository = match assistant_repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.get_assistant(&assistant_id).await {
        Ok(Some(row)) => ok(json!({"assistant": assistant_json(&row)})),
        Ok(None) => not_found(format!("assistant `{assistant_id}`")),
        Err(error) => map_error(error),
    }
}

async fn assistant_graph(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    let _ = principal;
    let repository = match assistant_repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let row = match repository.get_assistant(&assistant_id).await {
        Ok(Some(row)) => row,
        Ok(None) => return not_found(format!("assistant `{assistant_id}`")),
        Err(error) => return map_error(error),
    };
    let value = assistant_json(&row);
    let mut nodes = vec![
        json!({"id": assistant_id, "kind": "assistant", "label": value.get("name").cloned().unwrap_or(Value::Null)}),
    ];
    let mut edges = Vec::new();
    if let Some(model) = value.get("model").and_then(Value::as_str) {
        nodes.push(json!({"id": model, "kind": "model", "label": model}));
        edges.push(json!({"from": assistant_id, "to": model, "kind": "uses_model"}));
    }
    if let Some(threads) = value.get("threads").and_then(Value::as_array) {
        for thread in threads {
            if let Some(id) = thread.get("id").and_then(Value::as_str) {
                nodes.push(json!({"id": id, "kind": "thread", "label": id}));
                edges.push(json!({"from": assistant_id, "to": id, "kind": "owns_thread"}));
            }
        }
    }
    ok(json!({
        "assistant_id": assistant_id,
        "nodes": nodes,
        "edges": edges,
        "node_count": nodes.len(),
        "edge_count": edges.len(),
    }))
}

async fn assistant_schemas(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    let _ = principal;
    let repository = match assistant_repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    match repository.get_assistant(&assistant_id).await {
        Ok(Some(_)) => ok(json!({
            "assistant_id": assistant_id,
            "schemas": {
                "assistant": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "object": {"type": "string", "const": "assistant"},
                        "name": {"type": ["string", "null"]},
                        "model": {"type": ["string", "null"]},
                        "instructions": {"type": ["string", "null"]},
                    },
                },
                "thread": {
                    "type": "object",
                    "properties": {"id": {"type": "string"}, "object": {"type": "string", "const": "thread"}},
                },
                "message": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "role": {"type": "string", "enum": ["user", "assistant", "system"]},
                        "content": {"type": "string"},
                    },
                },
            },
            "detail": "the OpenAI-compatible schemas these routes implement",
        })),
        Ok(None) => not_found(format!("assistant `{assistant_id}`")),
        Err(error) => map_error(error),
    }
}

async fn search_assistants(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let _ = principal;
    let repository = match assistant_repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let needle = body
        .get("query")
        .and_then(Value::as_str)
        .map(|query| query.trim().to_lowercase())
        .unwrap_or_default();
    let limit = body
        .get("limit")
        .and_then(Value::as_u64)
        .map(|limit| limit as usize)
        .unwrap_or(20)
        .clamp(1, 100);
    let rows = match repository.list_assistants(limit.max(50)).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let mut hits = Vec::new();
    for row in rows {
        let value = assistant_json(&row);
        let haystack = ["name", "instructions", "model"]
            .iter()
            .filter_map(|key| value.get(*key).and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if needle.is_empty() || haystack.contains(&needle) {
            hits.push(value);
            if hits.len() >= limit {
                break;
            }
        }
    }
    ok(json!({
        "assistants": hits,
        "count": hits.len(),
        "query": needle,
        "scanned": "bounded by the repository page size",
    }))
}
