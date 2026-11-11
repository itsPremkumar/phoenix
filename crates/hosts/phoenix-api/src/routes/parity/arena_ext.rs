//! Arena: run creation, pairings, scoring cards, winner and lifecycle control.
//!
//! `parity::office` serves the arena configuration, profiles and the run list. This
//! module owns the run itself: creating it, generating its pairings, recording result
//! cards, computing the winner, pausing/stopping and deleting it.
//!
//! The arithmetic is real, not decorative:
//!
//! * `estimate` computes the number of pairings a round-robin of `n` profiles produces
//!   over `r` rounds: `r * n * (n - 1) / 2`.
//! * `pairings` enumerates exactly those pairs (deterministically, in profile order) and
//!   annotates each with any recorded outcome.
//! * `winner` ranks the **recorded** scores and returns `null` with a reason when no card
//!   has been recorded. It never invents a result.
//!
//! Run state machine: `created -> running -> stopped`, with `paused` between running and
//! stopped, and `resumed` returning to running. A run with recorded cards cannot be
//! deleted; that would destroy evidence.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate_with_state, new_id,
    not_found, ok, record_json, required_str,
};
use crate::AppState;

const RUN: &str = "arena_run";
const CONFIG: &str = "arena_config";
const CONFIG_ID: &str = "config";

/// The arena routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/arena/estimate", post(estimate))
        .route("/api/arena/runs", post(create_run))
        .route("/api/arena/runs/{run_id}", get(get_run).delete(delete_run))
        .route("/api/arena/runs/{run_id}/resume", post(resume_run))
        .route("/api/arena/runs/{run_id}/pairings", get(pairings))
        .route("/api/arena/runs/{run_id}/winner", get(winner))
        .route("/api/arena/runs/{run_id}/card", post(record_card))
        .route("/api/arena/runs/{run_id}/stop", post(stop_run))
}

fn profiles_from(body: &Value) -> Vec<String> {
    body.get("profiles")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn pairing_count(profiles: usize, rounds: u64) -> u64 {
    if profiles < 2 {
        return 0;
    }
    rounds * (profiles as u64) * ((profiles as u64) - 1) / 2
}

async fn estimate(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    let profiles = profiles_from(&body);
    if profiles.len() < 2 {
        return bad("at least two profiles are required to estimate an arena run");
    }
    let rounds = body
        .get("rounds")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 50);
    ok(json!({
        "profiles": profiles.len(),
        "rounds": rounds,
        "pairings": pairing_count(profiles.len(), rounds),
        "formula": "rounds * n * (n - 1) / 2",
        "note": "pairing count only; no token or cost estimate is derived because execution does not run here",
    }))
}

async fn create_run(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let profiles = profiles_from(&body);
    if profiles.len() < 2 {
        return bad("at least two profiles are required");
    }
    let rounds = body
        .get("rounds")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 50);
    let id = body
        .get("run_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("arena"));
    let record = json!({
        "run_id": id,
        "profiles": profiles,
        "rounds": rounds,
        "pairings": pairing_count(profiles.len(), rounds),
        "cards": [],
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(RUN, &id, "created", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, RUN, &id, "arena_run_created", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn get_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, RUN, &run_id).await {
        Ok(record) => {
            let events = ledger.events(RUN, &run_id, 0, 200).await;
            let mut value = record_json(&record);
            value["cards"] = json!(record
                .body
                .get("cards")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0));
            if let Ok(events) = events {
                value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
            }
            ok(value)
        }
        Err(response) => response,
    }
}

async fn resume_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, RUN, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == "running" {
        return ok(json!({"run_id": run_id, "state": "running", "changed": false}));
    }
    if matches!(record.state.as_str(), "stopped" | "completed") {
        return conflict(format!(
            "run `{run_id}` is `{}` and cannot resume",
            record.state
        ));
    }
    match mutate_with_state(&ledger, RUN, &run_id, Some("running"), |current| {
        current["resumed_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, RUN, &run_id, "arena_run_resumed", json!({})).await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn stop_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let record = match load(&ledger, RUN, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == "stopped" {
        return ok(json!({"run_id": run_id, "state": "stopped", "changed": false}));
    }
    match mutate_with_state(&ledger, RUN, &run_id, Some("stopped"), |current| {
        current["stopped_at"] = json!(crate::routes::iso_now());
        current["stop_reason"] = json!(reason);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                RUN,
                &run_id,
                "arena_run_stopped",
                json!({"reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn delete_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, RUN, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == "running" {
        return conflict("stop the run before deleting it");
    }
    if record
        .body
        .get("cards")
        .and_then(Value::as_array)
        .map(|cards| !cards.is_empty())
        .unwrap_or(false)
    {
        return conflict("a run with recorded cards cannot be deleted; it is evidence");
    }
    match ledger.delete(RUN, &run_id).await {
        Ok(true) => ok(json!({"run_id": run_id, "deleted": true})),
        Ok(false) => not_found(format!("arena run `{run_id}`")),
        Err(error) => map_error(error),
    }
}

async fn pairings(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, RUN, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let profiles: Vec<String> = record
        .body
        .get("profiles")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let rounds = record
        .body
        .get("rounds")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    let cards: Vec<Value> = record
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut rows = Vec::new();
    for round in 1..=rounds {
        for i in 0..profiles.len() {
            for j in (i + 1)..profiles.len() {
                let a = &profiles[i];
                let b = &profiles[j];
                let outcome = cards.iter().find(|card| {
                    card.get("round").and_then(Value::as_u64) == Some(round)
                        && card.get("profile").and_then(Value::as_str) == Some(a.as_str())
                        && card.get("opponent").and_then(Value::as_str) == Some(b.as_str())
                });
                rows.push(json!({
                    "round": round,
                    "a": a,
                    "b": b,
                    "outcome": outcome.cloned().unwrap_or(Value::Null),
                }));
            }
        }
    }
    ok(json!({
        "run_id": run_id,
        "pairings": rows,
        "count": rows.len(),
        "recorded": cards.len(),
    }))
}

async fn record_card(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let profile = match required_str(&body, "profile") {
        Ok(profile) => profile,
        Err(response) => return response,
    };
    let score = match body.get("score").and_then(Value::as_f64) {
        Some(score) => score,
        None => return bad("`score` is required and must be a number"),
    };
    let record = match load(&ledger, RUN, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(record.state.as_str(), "stopped" | "completed") {
        return conflict(format!(
            "run `{run_id}` is `{}`; no further cards can be recorded",
            record.state
        ));
    }
    let known = record
        .body
        .get("profiles")
        .and_then(Value::as_array)
        .map(|profiles| {
            profiles
                .iter()
                .any(|value| value.as_str() == Some(profile.as_str()))
        })
        .unwrap_or(false);
    if !known {
        return bad(format!("`{profile}` is not a profile in this run"));
    }
    let card = json!({
        "profile": profile,
        "opponent": body.get("opponent").cloned().unwrap_or(Value::Null),
        "round": body.get("round").cloned().unwrap_or(json!(1)),
        "score": score,
        "notes": body.get("notes").cloned().unwrap_or(Value::Null),
        "at": crate::routes::iso_now(),
    });
    let next_state = if record.state == "created" {
        "running"
    } else {
        record.state.as_str()
    };
    match mutate_with_state(&ledger, RUN, &run_id, Some(next_state), |current| {
        if !current.get("cards").map(Value::is_array).unwrap_or(false) {
            current["cards"] = json!([]);
        }
        current["cards"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(card.clone());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                RUN,
                &run_id,
                "arena_card_recorded",
                json!({"profile": card["profile"], "score": score}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn winner(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, RUN, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let cards = record
        .body
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if cards.is_empty() {
        return ok(json!({
            "run_id": run_id,
            "winner": Value::Null,
            "reason": "no result cards have been recorded for this run",
        }));
    }
    let mut totals: BTreeMap<String, (f64, usize)> = BTreeMap::new();
    for card in &cards {
        let Some(profile) = card.get("profile").and_then(Value::as_str) else {
            continue;
        };
        let score = card.get("score").and_then(Value::as_f64).unwrap_or(0.0);
        let entry = totals.entry(profile.to_owned()).or_insert((0.0, 0));
        entry.0 += score;
        entry.1 += 1;
    }
    let mut ranking: Vec<(String, f64, usize)> = totals
        .into_iter()
        .map(|(profile, (total, count))| (profile, total, count))
        .collect();
    ranking.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let rows: Vec<Value> = ranking
        .iter()
        .map(|(profile, total, count)| json!({"profile": profile, "total_score": total, "cards": count}))
        .collect();
    let winner = ranking.first().map(|(profile, _, _)| profile.clone());
    ok(json!({
        "run_id": run_id,
        "winner": winner,
        "ranking": rows,
        "cards": cards.len(),
    }))
}
