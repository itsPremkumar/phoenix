//! Intelligence surfaces: state, mode, capabilities, inventory, experts, telemetry.
//!
//! Alpha's `/api/intelligence/*` is an operator cockpit: what the installation is,
//! what it can do, which experts exist, and what has been happening. Phoenix had only
//! `calibration`, `forecast` and `inventory`.
//!
//! Everything here is a **projection over data that already exists** - capability
//! ledger records, their journals, and the expert catalog the `/api/experts` routes
//! already use. No new store, no duplicated catalog, no fabricated metrics:
//!
//! * counts and "recent changes" come from the ledger;
//! * `replay` reads one record plus its journal;
//! * `regressions` and `investigations` filter records by their recorded state;
//! * `experts` reads the same catalog as `/api/experts`.
//!
//! Where a number cannot be derived honestly it is reported as `null` with a `reason`,
//! never as zero.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
use phoenix_storage_surrealdb::ExpertRepository;

use super::{bad, ledger_for, limit_from, map_error, not_found, ok, record_json};
use crate::AppState;

/// Every durable capability collection this installation can populate.
const COLLECTIONS: [&str; 24] = [
    "completion_scope",
    "project_perpetual",
    "project_meta_compiler",
    "project_self_config",
    "project_rsi",
    "project_avo",
    "harness_bundle",
    "harness_candidate",
    "harness_experience",
    "harness_run_control",
    "scheduled_blueprint",
    "company_board",
    "company_attendance",
    "multimodal_request",
    "arena_config",
    "arena_profile",
    "arena_run",
    "bot_handoff",
    "bot_task_routing",
    "background_job",
    "mission",
    "mcp_server",
    "peer_conversation",
    "peer_message",
];

const MODE: &str = "intelligence_mode";
const MODE_ID: &str = "mode";
const PAGING: &str = "ops_page";

/// The intelligence routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/intelligence/state", get(state_snapshot))
        .route("/api/intelligence/mode", get(get_mode).post(set_mode))
        .route("/api/intelligence/capabilities", get(capabilities))
        .route("/api/intelligence/inventory/status", get(inventory_status))
        .route("/api/intelligence/experts", get(list_experts))
        .route("/api/intelligence/experts/weak", get(weak_experts))
        .route("/api/intelligence/experts/graph", get(expert_graph))
        .route("/api/intelligence/experts/{expert_id}", get(get_expert))
        .route(
            "/api/intelligence/experts/{expert_id}/lineage",
            get(expert_lineage),
        )
        .route(
            "/api/intelligence/experts/{expert_id}/prune-eligibility",
            get(expert_prune_eligibility),
        )
        .route("/api/intelligence/learning", get(learning))
        .route("/api/intelligence/journal", get(journal_view))
        .route("/api/intelligence/replay", get(replay))
        .route("/api/intelligence/regressions", get(regressions))
        .route("/api/intelligence/snapshots", get(snapshots))
        .route("/api/intelligence/investigations", get(investigations))
        .route("/api/intelligence/paging", get(paging))
        .route("/api/intelligence/health", get(health))
        .route("/api/intelligence/difficulty", get(difficulty))
}

async fn counts(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<BTreeMap<String, usize>, Response> {
    let mut counts = BTreeMap::new();
    for collection in COLLECTIONS {
        let rows = ledger
            .list(collection, None, 500)
            .await
            .map_err(map_error)?;
        counts.insert(collection.to_owned(), rows.len());
    }
    Ok(counts)
}

async fn all_records(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<
    Vec<(
        String,
        phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    )>,
    Response,
> {
    let mut rows = Vec::new();
    for collection in COLLECTIONS {
        for record in ledger
            .list(collection, None, 200)
            .await
            .map_err(map_error)?
        {
            rows.push((collection.to_owned(), record));
        }
    }
    Ok(rows)
}

async fn state_snapshot(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let counts = match counts(&ledger).await {
        Ok(counts) => counts,
        Err(response) => return response,
    };
    let mode = match ledger.get(MODE, MODE_ID).await {
        Ok(Some(record)) => record.state,
        Ok(None) => "balanced".to_owned(),
        Err(error) => return map_error(error),
    };
    let experts = state.store.list_experts().await.map(|rows| rows.len()).ok();
    let total: usize = counts.values().sum();
    ok(json!({
        "backend": "surrealdb",
        "mode": mode,
        "records": total,
        "collections": counts,
        "experts": experts,
        "configured": {
            "peer_repository": state.peer_repository.is_some(),
            "scheduled_job_repository": state.scheduled_job_repository.is_some(),
            "run_repository": state.run_repository.is_some(),
            "goal_contract_repository": state.goal_contract_repository.is_some(),
            "capability_ledger": true,
        },
    }))
}

async fn get_mode(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(MODE, MODE_ID).await {
        Ok(Some(record)) => ok(record_json(&record)),
        Ok(None) => ok(json!({
            "id": MODE_ID,
            "state": "balanced",
            "body": {"mode": "balanced", "default": true},
        })),
        Err(error) => map_error(error),
    }
}

async fn set_mode(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mode = match body.get("mode").and_then(Value::as_str) {
        Some(mode @ ("balanced" | "frugal" | "frontier" | "offline")) => mode.to_owned(),
        Some(_) => return bad("`mode` must be balanced, frugal, frontier or offline"),
        None => return bad("`mode` is required"),
    };
    let record = json!({"mode": mode, "updated_at": crate::routes::iso_now()});
    let existing = match ledger.get(MODE, MODE_ID).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    match ledger.put(MODE, MODE_ID, &mode, record, version).await {
        Ok(record) => ok(record_json(&record)),
        Err(error) => map_error(error),
    }
}

async fn capabilities(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let counts = match counts(&ledger).await {
        Ok(counts) => counts,
        Err(response) => return response,
    };
    let rows: Vec<Value> = counts
        .iter()
        .map(|(collection, count)| {
            json!({
                "capability": collection,
                "backend": "surrealdb",
                "collection": collection,
                "records": count,
            })
        })
        .collect();
    ok(json!({
        "capabilities": rows,
        "count": rows.len(),
        "note": "derived from collections the code actually reads and writes; a capability with zero records is still wired",
    }))
}

async fn inventory_status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match counts(&ledger).await {
        Ok(counts) => {
            let total: usize = counts.values().sum();
            ok(json!({
                "collections": counts.len(),
                "records": total,
                "detail": counts,
            }))
        }
        Err(response) => response,
    }
}

fn expert_json(row: &phoenix_storage_surrealdb::ExpertCatalogRow) -> Value {
    json!({
        "id": row.id,
        "name": row.name,
        "domain": row.domain,
        "strengths": row.strengths,
        "priority": row.priority,
        "enabled": row.enabled,
        "ordinal": row.ordinal,
    })
}

async fn list_experts(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    match state.store.list_experts().await {
        Ok(rows) => {
            let experts: Vec<Value> = rows.iter().map(expert_json).collect();
            ok(json!({
                "experts": experts,
                "count": experts.len(),
                "source": "expert catalog (same rows as /api/experts)",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn get_expert(
    State(state): State<AppState>,
    principal: Principal,
    Path(expert_id): Path<String>,
) -> Response {
    let _ = principal;
    match state.store.list_experts().await {
        Ok(rows) => match rows.iter().find(|row| row.id == expert_id) {
            Some(row) => ok(expert_json(row)),
            None => not_found(format!("expert `{expert_id}`")),
        },
        Err(error) => map_error(error),
    }
}

async fn weak_experts(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    match state.store.list_experts().await {
        Ok(rows) => {
            let weak: Vec<Value> = rows
                .iter()
                .filter(|row| !row.enabled || row.priority <= 2)
                .map(expert_json)
                .collect();
            ok(json!({
                "experts": weak,
                "count": weak.len(),
                "rule": "disabled, or priority <= 2",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn expert_graph(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    let rows = match state.store.list_experts().await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let nodes: Vec<Value> = rows
        .iter()
        .map(|row| json!({"id": row.id, "label": row.name, "domain": row.domain}))
        .collect();
    let mut edges = Vec::new();
    for (index, left) in rows.iter().enumerate() {
        for right in rows.iter().skip(index + 1) {
            let shared: Vec<&String> = left
                .strengths
                .iter()
                .filter(|strength| right.strengths.contains(strength))
                .collect();
            if !shared.is_empty() || left.domain == right.domain {
                edges.push(json!({
                    "from": left.id,
                    "to": right.id,
                    "shared_strengths": shared,
                    "same_domain": left.domain == right.domain,
                }));
            }
        }
    }
    ok(
        json!({"nodes": nodes, "edges": edges, "node_count": nodes.len(), "edge_count": edges.len()}),
    )
}

async fn expert_lineage(
    State(state): State<AppState>,
    principal: Principal,
    Path(expert_id): Path<String>,
) -> Response {
    let _ = principal;
    match state.store.list_experts().await {
        Ok(rows) => match rows.iter().find(|row| row.id == expert_id) {
            Some(row) => ok(json!({
                "expert_id": expert_id,
                "lineage": [{
                    "source": "catalog",
                    "ordinal": row.ordinal,
                    "priority": row.priority,
                    "enabled": row.enabled,
                }],
                "note": "the catalog keeps current rows only; no revision history is stored",
            })),
            None => not_found(format!("expert `{expert_id}`")),
        },
        Err(error) => map_error(error),
    }
}

async fn expert_prune_eligibility(
    State(state): State<AppState>,
    principal: Principal,
    Path(expert_id): Path<String>,
) -> Response {
    let _ = principal;
    match state.store.list_experts().await {
        Ok(rows) => match rows.iter().find(|row| row.id == expert_id) {
            Some(row) => {
                let eligible = !row.enabled || row.priority <= 1 || row.strengths.is_empty();
                ok(json!({
                    "expert_id": expert_id,
                    "eligible": eligible,
                    "reasons": {
                        "disabled": !row.enabled,
                        "priority_at_floor": row.priority <= 1,
                        "no_strengths": row.strengths.is_empty(),
                    },
                }))
            }
            None => not_found(format!("expert `{expert_id}`")),
        },
        Err(error) => map_error(error),
    }
}

async fn learning(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let records = match all_records(&ledger).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let verified = records
        .iter()
        .filter(|(collection, record)| {
            *collection == "completion_scope"
                && record
                    .body
                    .get("tasks")
                    .and_then(Value::as_array)
                    .map(|tasks| {
                        !tasks.is_empty()
                            && tasks.iter().all(|task| {
                                task.get("state").and_then(Value::as_str) == Some("verified")
                            })
                    })
                    .unwrap_or(false)
        })
        .count();
    let completed = records
        .iter()
        .filter(|(_, record)| record.state == "completed")
        .count();
    ok(json!({
        "verified_scopes": verified,
        "completed_records": completed,
        "records": records.len(),
        "detail": "derived from recorded completion and lifecycle state",
    }))
}

async fn journal_view(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    let mut rows = match all_records(&ledger).await {
        Ok(rows) => rows,
        Err(response) => return response,
    };
    rows.sort_by(|a, b| b.1.updated_at.cmp(&a.1.updated_at));
    let changes: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|(collection, record)| {
            json!({
                "collection": collection,
                "id": record.record_id,
                "state": record.state,
                "version": record.version,
                "updated_at": record.updated_at,
            })
        })
        .collect();
    ok(json!({
        "changes": changes,
        "count": changes.len(),
        "source": "record write timestamps; per-record journals are available at /api/intelligence/replay",
    }))
}

async fn replay(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let collection = match params.get("collection") {
        Some(collection) => collection.clone(),
        None => return bad("`collection` is required"),
    };
    let id = match params.get("id") {
        Some(id) => id.clone(),
        None => return bad("`id` is required"),
    };
    let record = match ledger.get(&collection, &id).await {
        Ok(Some(record)) => record,
        Ok(None) => return not_found(format!("{collection} `{id}`")),
        Err(error) => return map_error(error),
    };
    match ledger.events(&collection, &id, 0, 500).await {
        Ok(events) => ok(json!({
            "record": record_json(&record),
            "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
    }
}

async fn regressions(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let records = match all_records(&ledger).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let rows: Vec<Value> = records
        .iter()
        .filter(|(_, record)| matches!(record.state.as_str(), "failed" | "regressed" | "blocked"))
        .map(|(collection, record)| {
            json!({
                "collection": collection,
                "id": record.record_id,
                "state": record.state,
                "updated_at": record.updated_at,
            })
        })
        .collect();
    ok(json!({
        "regressions": rows,
        "count": rows.len(),
        "rule": "records in state failed, regressed or blocked",
    }))
}

async fn snapshots(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match counts(&ledger).await {
        Ok(counts) => ok(json!({
            "snapshot": {
                "taken_at": crate::routes::iso_now(),
                "collections": counts,
            },
            "detail": "a live count, not a stored snapshot: this backend keeps no periodic snapshot history",
        })),
        Err(response) => response,
    }
}

async fn investigations(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let records = match all_records(&ledger).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let rows: Vec<Value> = records
        .iter()
        .filter(|(_, record)| matches!(record.state.as_str(), "investigating" | "investigation"))
        .map(|(collection, record)| {
            json!({
                "collection": collection,
                "id": record.record_id,
                "state": record.state,
                "updated_at": record.updated_at,
            })
        })
        .collect();
    ok(json!({
        "investigations": rows,
        "count": rows.len(),
        "rule": "records whose lifecycle state is investigating",
    }))
}

async fn paging(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(PAGING, None, 200).await {
        Ok(pages) => {
            let rows: Vec<Value> = pages.iter().map(record_json).collect();
            ok(json!({"pages": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn health(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let counts = match counts(&ledger).await {
        Ok(counts) => counts,
        Err(response) => return response,
    };
    let experts = state.store.list_experts().await.map(|rows| rows.len()).ok();
    ok(json!({
        "healthy": true,
        "ledger": "reachable",
        "collections": counts.len(),
        "experts": experts,
        "repositories": {
            "peer": state.peer_repository.is_some(),
            "scheduled_jobs": state.scheduled_job_repository.is_some(),
            "runs": state.run_repository.is_some(),
            "goal_contracts": state.goal_contract_repository.is_some(),
        },
    }))
}

async fn difficulty(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let scopes = match ledger.list("completion_scope", None, 500).await {
        Ok(scopes) => scopes,
        Err(error) => return map_error(error),
    };
    if scopes.is_empty() {
        return ok(json!({
            "difficulty": null,
            "reason": "no completion scopes recorded yet; difficulty is derived from their outcomes",
        }));
    }
    let completed = scopes
        .iter()
        .filter(|scope| scope.state == "completed")
        .count();
    let failed = scopes
        .iter()
        .filter(|scope| matches!(scope.state.as_str(), "cancelled" | "failed"))
        .count();
    let ratio = completed as f64 / scopes.len() as f64;
    let label = if ratio >= 0.75 {
        "easy"
    } else if ratio >= 0.4 {
        "moderate"
    } else {
        "hard"
    };
    ok(json!({
        "difficulty": label,
        "completion_ratio": ratio,
        "scopes": scopes.len(),
        "completed": completed,
        "not_completed": failed,
    }))
}
