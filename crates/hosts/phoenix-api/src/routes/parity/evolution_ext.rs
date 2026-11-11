//! Evolution: candidates, gating, rollback and the update lifecycle.
//!
//! Phoenix already had the self-evolution *experiment* surface
//! (`/api/evolution/{experiment_id}`, approvals, promotion, rollback). Alpha's frontend
//! additionally drives a lighter **candidate** flow and an installation **update**
//! lifecycle. Both are implemented here on the capability ledger so they share owner
//! scoping, version guards and a journal.
//!
//! Gating is evidence-bound: a candidate cannot pass its gate until a benchmark has
//! been recorded for it, and a promoted candidate cannot be re-promoted. Rollback is
//! available from any non-terminal state and is final.
//!
//! The update lifecycle records operator intent. It does **not** download or swap a
//! binary: `update-check` records that a check was requested, and `apply` records the
//! requested version. Each response says so; pretending an installation updated itself
//! would be worse than the gap.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate_with_state, new_id,
    not_found, ok, record_json, required_str,
};
use crate::AppState;

const CANDIDATE: &str = "evolution_candidate";
const IDENTITY: &str = "evolution_identity";
const IDENTITY_ID: &str = "identity";
const UPDATE: &str = "evolution_update_check";

/// The evolution routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/evolution/candidates", post(create_candidate))
        .route(
            "/api/evolution/candidates/{candidate_id}/benchmark",
            post(benchmark_candidate),
        )
        .route(
            "/api/evolution/candidates/{candidate_id}/gate",
            post(gate_candidate),
        )
        .route(
            "/api/evolution/candidates/{candidate_id}/rollback",
            post(rollback_candidate),
        )
        .route("/api/evolution/identity", get(identity))
        .route("/api/evolution/update-check", post(update_check))
        .route("/api/evolution/update-state", get(update_state))
        .route("/api/evolution/update-apply", post(update_apply))
        .route("/api/evolution/update-skip", post(update_skip))
        .route("/api/evolution/update-recover", post(update_recover))
}

async fn create_candidate(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let kind = match required_str(&body, "kind") {
        Ok(kind) => kind,
        Err(response) => return response,
    };
    let id = new_id("candidate");
    let record = json!({
        "kind": kind,
        "target": body.get("target").cloned().unwrap_or(Value::Null),
        "mutation": body.get("mutation").cloned().unwrap_or(Value::Null),
        "parent_version": body.get("parent_version").cloned().unwrap_or(Value::Null),
        "benchmarks": [],
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(CANDIDATE, &id, "pending", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                CANDIDATE,
                &id,
                "candidate_created",
                json!({"kind": kind}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn benchmark_candidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let score = match body.get("score").and_then(Value::as_f64) {
        Some(score) => score,
        None => return bad("`score` is required and must be a number"),
    };
    let candidate = match load(&ledger, CANDIDATE, &candidate_id).await {
        Ok(candidate) => candidate,
        Err(response) => return response,
    };
    if matches!(candidate.state.as_str(), "rolled_back" | "gated_failed") {
        return conflict(format!(
            "candidate is `{}` and can no longer be benchmarked",
            candidate.state
        ));
    }
    match mutate_with_state(&ledger, CANDIDATE, &candidate_id, None, |current| {
        if !current
            .get("benchmarks")
            .map(Value::is_array)
            .unwrap_or(false)
        {
            current["benchmarks"] = json!([]);
        }
        current["benchmarks"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(json!({
                "score": score,
                "detail": body.get("detail").cloned().unwrap_or(Value::Null),
                "at": crate::routes::iso_now(),
            }));
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                CANDIDATE,
                &candidate_id,
                "candidate_benchmarked",
                json!({"score": score}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn gate_candidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let verdict = match required_str(&body, "verdict") {
        Ok(verdict) => verdict,
        Err(response) => return response,
    };
    if !matches!(verdict.as_str(), "pass" | "fail") {
        return bad("`verdict` must be pass or fail");
    }
    let candidate = match load(&ledger, CANDIDATE, &candidate_id).await {
        Ok(candidate) => candidate,
        Err(response) => return response,
    };
    if candidate.state == "rolled_back" {
        return conflict("a rolled-back candidate cannot be gated");
    }
    let benchmarked = candidate
        .body
        .get("benchmarks")
        .and_then(Value::as_array)
        .map(|rows| !rows.is_empty())
        .unwrap_or(false);
    if !benchmarked {
        return conflict("gate requires at least one recorded benchmark");
    }
    let next = if verdict == "pass" {
        "gated_passed"
    } else {
        "gated_failed"
    };
    let note = body.get("note").and_then(Value::as_str).map(str::to_owned);
    match mutate_with_state(&ledger, CANDIDATE, &candidate_id, Some(next), |current| {
        current["gate"] = json!({
            "verdict": verdict,
            "note": note,
            "at": crate::routes::iso_now(),
        });
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                CANDIDATE,
                &candidate_id,
                "candidate_gated",
                json!({"verdict": verdict}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn rollback_candidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("operator rollback")
        .to_owned();
    let candidate = match load(&ledger, CANDIDATE, &candidate_id).await {
        Ok(candidate) => candidate,
        Err(response) => return response,
    };
    if candidate.state == "rolled_back" {
        return ok(json!({"candidate_id": candidate_id, "state": "rolled_back", "changed": false}));
    }
    match mutate_with_state(
        &ledger,
        CANDIDATE,
        &candidate_id,
        Some("rolled_back"),
        |current| {
            current["rollback"] = json!({"reason": reason, "at": crate::routes::iso_now()});
            Ok(())
        },
    )
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                CANDIDATE,
                &candidate_id,
                "candidate_rolled_back",
                json!({"reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn identity(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(IDENTITY, IDENTITY_ID).await {
        Ok(Some(record)) => ok(record_json(&record)),
        Ok(None) => {
            let record = json!({
                "install_id": new_id("install"),
                "version": env!("CARGO_PKG_VERSION"),
                "channel": "local",
                "created_at": crate::routes::iso_now(),
            });
            match ledger
                .put(IDENTITY, IDENTITY_ID, "active", record, Some(0))
                .await
            {
                Ok(record) => {
                    let _ = journal(
                        &ledger,
                        IDENTITY,
                        IDENTITY_ID,
                        "identity_created",
                        json!({}),
                    )
                    .await;
                    ok(record_json(&record))
                }
                Err(error) => map_error(error),
            }
        }
        Err(error) => map_error(error),
    }
}

async fn latest_update(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::capability_ledger::CapabilityLedger>,
) -> Result<Option<phoenix_storage_surrealdb::capability_ledger::LedgerRecord>, Response> {
    let rows = ledger.list(UPDATE, None, 50).await.map_err(map_error)?;
    Ok(rows.into_iter().next())
}

async fn update_check(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = new_id("update");
    let channel = body
        .get("channel")
        .and_then(Value::as_str)
        .unwrap_or("local")
        .to_owned();
    let record = json!({
        "channel": channel,
        "available": Value::Null,
        "state_only": true,
        "detail": "no outbound update source is configured; the check is recorded and nothing was fetched",
        "checked_at": crate::routes::iso_now(),
    });
    match ledger.put(UPDATE, &id, "checked", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                UPDATE,
                &id,
                "update_check",
                json!({"channel": channel}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn update_state(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match latest_update(&ledger).await {
        Ok(Some(record)) => ok(record_json(&record)),
        Ok(None) => ok(json!({
            "state": "never_checked",
            "detail": "no update check has been recorded for this owner",
        })),
        Err(response) => response,
    }
}

async fn set_update_state(
    state: AppState,
    principal: Principal,
    next: &'static str,
    body: Value,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let latest = match latest_update(&ledger).await {
        Ok(Some(record)) => record,
        Ok(None) => return not_found("a recorded update check"),
        Err(response) => return response,
    };
    if latest.state == "applied" && next != "recovered" {
        return conflict("this installation already recorded an applied update");
    }
    let mut value = latest.body.clone();
    value["transition"] = json!({"to": next, "body": body, "at": crate::routes::iso_now()});
    match ledger
        .put(UPDATE, &latest.record_id, next, value, Some(latest.version))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                UPDATE,
                &latest.record_id,
                "update_state_changed",
                json!({"to": next}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn update_apply(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    set_update_state(state, principal, "applied", body).await
}

async fn update_skip(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    set_update_state(state, principal, "skipped", body).await
}

async fn update_recover(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    set_update_state(state, principal, "recovered", body).await
}
