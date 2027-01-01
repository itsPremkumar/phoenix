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

const DELIBERATION: &str = "deliberation";
const PREDICTION: &str = "rsi_prediction";
const EXECUTIVE: &str = "enterprise_executive";
const DEPARTMENT: &str = "enterprise_department";
const DISCOVERY: &str = "enterprise_discovery";

pub fn router() -> Router<AppState> {
    Router::new()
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

async fn run_deliberation(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger.list(DISCOVERY, None, 200).await {
        Ok(rows) => {
            let entries: Vec<Value> = rows.iter().map(record_json).collect();
            ok(json!({"discovery": entries, "count": entries.len()}))
        }
        Err(error) => map_error(error),
    }
}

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

fn assistant_lookup_result(
    assistant_id: &str,
    result: phoenix_core::Result<Option<phoenix_storage_surrealdb::assistants::AssistantCompatRow>>,
) -> Result<phoenix_storage_surrealdb::assistants::AssistantCompatRow, Response> {
    match result {
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(not_found(format!("assistant `{assistant_id}`"))),
        Err(error) => Err(map_error(error)),
    }
}

async fn assistant_by_id(
    state: &AppState,
    assistant_id: &str,
) -> Result<phoenix_storage_surrealdb::assistants::AssistantCompatRow, Response> {
    let repository = assistant_repository(state)?;
    assistant_lookup_result(assistant_id, repository.get_assistant(assistant_id).await)
}

async fn get_assistant(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    let _ = principal;
    match assistant_by_id(&state, &assistant_id).await {
        Ok(row) => ok(json!({"assistant": assistant_json(&row)})),
        Err(response) => response,
    }
}

async fn assistant_graph(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    let _ = principal;
    let row = match assistant_by_id(&state, &assistant_id).await {
        Ok(row) => row,
        Err(response) => return response,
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
    match assistant_by_id(&state, &assistant_id).await {
        Ok(_) => ok(json!({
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
        Err(response) => response,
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

#[cfg(test)]
mod assistant_lookup_tests {
    use super::assistant_lookup_result;
    use phoenix_storage_surrealdb::assistants::AssistantCompatRow;

    #[test]
    fn assistant_lookup_preserves_found_rows() {
        let row = AssistantCompatRow {
            id: "asst_1".into(),
            bot_id: "bot_1".into(),
            name: "Researcher".into(),
            model: "provider/model".into(),
            instructions: "Research carefully".into(),
            state: "active".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        };

        let result = assistant_lookup_result("asst_1", Ok(Some(row.clone())))
            .map(|actual| actual.id)
            .map_err(|response| response.status());

        assert_eq!(result, Ok(row.id));
    }

    #[test]
    fn assistant_lookup_maps_missing_rows_to_not_found() {
        let status = assistant_lookup_result("missing", Ok(None))
            .err()
            .map(|response| response.status());

        assert_eq!(status, Some(axum::http::StatusCode::NOT_FOUND));
    }

    #[test]
    fn assistant_lookup_preserves_typed_repository_errors() {
        let status = assistant_lookup_result(
            "asst_1",
            Err(phoenix_core::PhoenixError::PermissionDenied(
                "assistant access is denied".into(),
            )),
        )
        .err()
        .map(|response| response.status());

        assert_eq!(status, Some(axum::http::StatusCode::FORBIDDEN));
    }
}
