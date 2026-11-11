//! Owner-scoped worker supervision over the shared SurrealDB capability ledger.
//!
//! Heartbeats are out-of-band worker reports. Phoenix does not claim that it can restart
//! arbitrary worker processes: recovery actions are recorded and their actual side effects
//! are reported explicitly. Worker snapshots, recent heartbeat deltas, anomaly reports and
//! recovery history share one bounded ledger document per worker. Normal heartbeats update
//! that snapshot without creating an unbounded append-only event per beat; registration,
//! anomaly changes and recovery requests are journalled.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};

use crate::routes::parity::{ledger_for, map_error, new_id, not_found, ok};
use crate::AppState;

const WORKER: &str = "supervision_worker";
const MAX_WORKER_ID_BYTES: usize = 128;
const MAX_ACTION_BYTES: usize = 1_000;
const MIN_LEASE_SECONDS: f64 = 5.0;
const MAX_LEASE_SECONDS: f64 = 3_600.0;
const FREEZE_THRESHOLD: usize = 3;
const MAX_HEARTBEATS: usize = 20;
const MAX_ANOMALIES: usize = 200;
const MAX_RECOVERIES: usize = 100;
const NO_WORKERS_REASON: &str = "no_worker_has_posted_a_heartbeat_to_this_process";

/// The supervision routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/supervision/heartbeat", post(ingest_heartbeat))
        .route("/api/supervision/fleet", get(fleet_health))
        .route("/api/supervision/observation", get(watchdog_observation))
        .route("/api/supervision/anomalies", get(list_anomalies))
        .route("/api/supervision/recover", post(trigger_recovery))
        .route("/api/supervision/adopt", post(adopt_orphans))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeartbeatRequest {
    worker_id: String,
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    progress_percent: f64,
    #[serde(default)]
    current_action: String,
    #[serde(default = "default_lease_seconds")]
    lease_seconds: f64,
    #[serde(default)]
    artifacts_count: u64,
    #[serde(default)]
    step_index: u64,
    #[serde(default)]
    cpu_usage: f64,
    #[serde(default)]
    memory_mb: f64,
}

fn default_lease_seconds() -> f64 {
    60.0
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerQuery {
    worker_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoverRequest {
    worker_id: String,
    #[serde(default)]
    successor_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdoptRequest {
    supervisor_id: String,
}

fn worker_record_id(worker_id: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(worker_id.as_bytes());
    format!("worker_{}", hex::encode(digest))
}

fn valid_worker_id(worker_id: &str) -> bool {
    !worker_id.trim().is_empty()
        && worker_id.trim() == worker_id
        && !matches!(
            worker_id,
            "observed" | "observed_reason" | "observed_worker_count" | "watching"
        )
        && worker_id.len() <= MAX_WORKER_ID_BYTES
        && !worker_id.chars().any(char::is_control)
}

fn timestamp_seconds() -> f64 {
    Utc::now().timestamp_millis() as f64 / 1_000.0
}

fn validate_heartbeat(body: &HeartbeatRequest) -> Result<(), &'static str> {
    if !valid_worker_id(&body.worker_id) {
        return Err(
            "worker_id must be non-empty, at most 128 bytes, and contain no control characters",
        );
    }
    if body
        .task_id
        .as_deref()
        .is_some_and(|task| task.len() > 200 || task.chars().any(char::is_control))
    {
        return Err("task_id must be at most 200 bytes and contain no control characters");
    }
    if !body.progress_percent.is_finite() || !(0.0..=100.0).contains(&body.progress_percent) {
        return Err("progress_percent must be from 0 to 100");
    }
    if !body.lease_seconds.is_finite()
        || !(MIN_LEASE_SECONDS..=MAX_LEASE_SECONDS).contains(&body.lease_seconds)
    {
        return Err("lease_seconds must be from 5 to 3600");
    }
    if body.current_action.len() > MAX_ACTION_BYTES
        || body.current_action.chars().any(char::is_control)
    {
        return Err("current_action must be at most 1000 bytes and contain no control characters");
    }
    if !body.cpu_usage.is_finite() || !(0.0..=100.0).contains(&body.cpu_usage) {
        return Err("cpu_usage must be from 0 to 100");
    }
    if !body.memory_mb.is_finite() || !(0.0..=1_048_576.0).contains(&body.memory_mb) {
        return Err("memory_mb must be from 0 to 1048576");
    }
    Ok(())
}

fn worker_heartbeat(record: Option<&LedgerRecord>) -> Vec<Value> {
    record
        .and_then(|record| record.body.get("heartbeats"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn open_anomalies(record: Option<&LedgerRecord>) -> Vec<Value> {
    record
        .and_then(|record| record.body.get("anomalies"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| row.get("state").and_then(Value::as_str) == Some("open"))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn expired_lease_anomaly(record: &LedgerRecord, now: f64) -> Option<Value> {
    let latest = &record.body["latest"];
    let worker_id = latest["worker_id"].as_str()?;
    let heartbeat_at = latest["timestamp"].as_f64()?;
    let lease = latest["lease_seconds"].as_f64()?;
    let elapsed = (now - heartbeat_at).max(0.0);
    if elapsed <= lease * 2.0 {
        return None;
    }
    let anomaly_id = format!("lease_expired_{}", record.record_id);
    if open_anomalies(Some(record)).iter().any(|anomaly| {
        anomaly.get("anomaly_id").and_then(Value::as_str) == Some(anomaly_id.as_str())
    }) {
        return None;
    }
    Some(json!({
        "anomaly_id": anomaly_id,
        "worker_id": worker_id,
        "anomaly_type": "lease_expired",
        "severity": "critical",
        "description": format!("Worker {worker_id} lease expired ({elapsed:.1}s elapsed > {lease:.1}s lease). Worker is considered dead."),
        "timestamp": heartbeat_at + lease * 2.0,
        "suggested_action": "successor_handoff",
        "details": {"elapsed_seconds": elapsed, "lease_seconds": lease},
        "state": "open",
    }))
}

fn effective_open_anomalies(record: &LedgerRecord, now: f64) -> Vec<Value> {
    let mut anomalies = open_anomalies(Some(record));
    if let Some(expired) = expired_lease_anomaly(record, now) {
        anomalies.push(expired);
    }
    anomalies
}

fn frozen_progress(history: &[Value]) -> Option<Value> {
    if history.len() < FREEZE_THRESHOLD {
        return None;
    }
    let recent = &history[history.len() - FREEZE_THRESHOLD..];
    let first = &recent[0];
    let last = &recent[recent.len() - 1];
    let task_id = last.get("task_id").and_then(Value::as_str)?;
    // Do not compare progress across task switches or idle heartbeats. A worker
    // is frozen only when the same active task remains unchanged throughout the
    // entire observation window.
    if recent
        .iter()
        .any(|heartbeat| heartbeat.get("task_id").and_then(Value::as_str) != Some(task_id))
    {
        return None;
    }
    let progress_delta = last["progress_percent"].as_f64()? - first["progress_percent"].as_f64()?;
    let artifact_delta =
        last["artifacts_count"].as_u64()? as i128 - first["artifacts_count"].as_u64()? as i128;
    let step_delta = last["step_index"].as_u64()? as i128 - first["step_index"].as_u64()? as i128;
    if last["progress_percent"].as_f64()? >= 100.0
        || progress_delta > 0.0
        || artifact_delta > 0
        || step_delta > 0
    {
        return None;
    }
    Some(json!({
        "anomaly_id": new_id("anomaly"),
        "worker_id": last["worker_id"],
        "anomaly_type": "progress_frozen",
        "severity": "high",
        "description": format!("Worker {worker_id} made no progress over {FREEZE_THRESHOLD} consecutive heartbeats on task '{task_id}'.", worker_id = last["worker_id"].as_str().unwrap_or("unknown")),
        "timestamp": timestamp_seconds(),
        "suggested_action": "hot_replace",
        "details": {
            "task_id": task_id,
            "progress_delta": progress_delta,
            "artifact_delta": artifact_delta,
            "step_delta": step_delta,
        },
        "state": "open",
    }))
}

async fn ingest_heartbeat(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<HeartbeatRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Create,
    ) {
        return response;
    }
    if let Err(message) = validate_heartbeat(&body) {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, message);
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record_id = worker_record_id(&body.worker_id);
    let current = match ledger.get(WORKER, &record_id).await {
        Ok(current) => current,
        Err(error) => return map_error(error),
    };
    let now = timestamp_seconds();
    let heartbeat = json!({
        "worker_id": body.worker_id,
        "task_id": body.task_id,
        "timestamp": now,
        "progress_percent": body.progress_percent,
        "current_action": body.current_action,
        "lease_seconds": body.lease_seconds,
        "artifacts_count": body.artifacts_count,
        "step_index": body.step_index,
        "cpu_usage": body.cpu_usage,
        "memory_mb": body.memory_mb,
    });
    let mut history = worker_heartbeat(current.as_ref());
    history.push(heartbeat);
    if history.len() > MAX_HEARTBEATS {
        history.drain(..history.len() - MAX_HEARTBEATS);
    }

    let mut anomalies = current
        .as_ref()
        .and_then(|record| record.body.get("anomalies"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // A fresh authenticated heartbeat proves the worker is alive again. Close
    // stale lease-expiry incidents while preserving the historical records.
    for anomaly in &mut anomalies {
        if anomaly["state"] == "open" && anomaly["anomaly_type"] == "lease_expired" {
            anomaly["state"] = json!("resolved");
            anomaly["resolved_at"] = json!(now);
            anomaly["resolution"] = json!("worker heartbeat resumed");
        }
    }
    let new_anomaly = frozen_progress(&history).filter(|candidate| {
        !anomalies.iter().any(|existing| {
            existing.get("state").and_then(Value::as_str) == Some("open")
                && existing.get("anomaly_type").and_then(Value::as_str) == Some("progress_frozen")
                && existing["details"]["task_id"] == candidate["details"]["task_id"]
        })
    });
    if let Some(anomaly) = &new_anomaly {
        anomalies.push(anomaly.clone());
        if anomalies.len() > MAX_ANOMALIES {
            anomalies.drain(..anomalies.len() - MAX_ANOMALIES);
        }
    }
    let latest = history.last().cloned().unwrap_or(Value::Null);
    let current_body = current
        .as_ref()
        .map(|record| record.body.clone())
        .unwrap_or_else(|| json!({}));
    let next_body = json!({
        "worker_id": body.worker_id,
        "latest": latest,
        "heartbeats": history,
        "anomalies": anomalies,
        "recoveries": current_body.get("recoveries").cloned().unwrap_or_else(|| json!([])),
        // Heartbeat is authoritative liveness evidence; clear recovery-state
        // projections that can otherwise survive after the worker returns.
        "status_override": Value::Null,
    });
    let expected = current.as_ref().map(|record| record.version).unwrap_or(0);
    let event_kind = if current.is_none() {
        Some("worker_registered")
    } else if new_anomaly.is_some() {
        Some("anomaly_detected")
    } else {
        None
    };
    let write = if let Some(event_kind) = event_kind {
        ledger
            .put_and_append_event(
                WORKER,
                &record_id,
                "reporting",
                next_body,
                Some(expected),
                event_kind,
                json!({
                    "task_id": body.task_id,
                    "progress_percent": body.progress_percent,
                    "step_index": body.step_index,
                    "anomaly": new_anomaly.clone(),
                }),
            )
            .await
            .map(|(record, _)| record)
    } else {
        ledger
            .put(WORKER, &record_id, "reporting", next_body, Some(expected))
            .await
    };
    if let Err(error) = write {
        return map_error(error);
    }
    let rows = new_anomaly.into_iter().collect::<Vec<_>>();
    ok(json!({
        "status": "heartbeat_recorded",
        "worker_id": body.worker_id,
        "new_anomalies_detected": rows,
    }))
}

fn fleet_status(record: &LedgerRecord, now: f64) -> Value {
    let latest = &record.body["latest"];
    let worker_id = latest["worker_id"].as_str().unwrap_or("unknown");
    let elapsed = (now - latest["timestamp"].as_f64().unwrap_or(now)).max(0.0);
    let lease = latest["lease_seconds"]
        .as_f64()
        .unwrap_or(default_lease_seconds());
    let overrides = record.body.get("status_override").and_then(Value::as_str);
    let open = effective_open_anomalies(record, now);
    let high_severity = open.iter().any(|anomaly| {
        matches!(
            anomaly.get("severity").and_then(Value::as_str),
            Some("high" | "critical")
        )
    });
    let status = overrides.unwrap_or_else(|| {
        if elapsed > lease * 2.0 {
            "failed"
        } else if elapsed > lease {
            "stalled"
        } else if high_severity {
            "degraded"
        } else if latest["task_id"].is_null() || latest["progress_percent"].as_f64() == Some(100.0)
        {
            "idle"
        } else {
            "busy"
        }
    });
    json!({
        "worker_id": worker_id,
        "status": status,
        "last_heartbeat_elapsed_seconds": (elapsed * 100.0).round() / 100.0,
        "lease_seconds": lease,
        "progress_percent": latest["progress_percent"],
        "active_task_id": latest["task_id"],
        "current_action": latest["current_action"],
        "cpu_usage": latest["cpu_usage"],
        "memory_mb": latest["memory_mb"],
        "unresolved_anomalies_count": open.len(),
    })
}

async fn list_workers(
    state: &AppState,
    principal: &Principal,
) -> Result<Vec<LedgerRecord>, Response> {
    let ledger = ledger_for(state, principal)?;
    ledger.list(WORKER, None, 500).await.map_err(map_error)
}

async fn fleet_health(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let records = match list_workers(&state, &principal).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let now = timestamp_seconds();
    let mut fleet = serde_json::Map::new();
    for record in &records {
        let status = fleet_status(record, now);
        if let Some(worker_id) = status.get("worker_id").and_then(Value::as_str) {
            fleet.insert(worker_id.to_owned(), status);
        }
    }
    let observed = !fleet.is_empty();
    let observed_reason = if observed { "" } else { NO_WORKERS_REASON };
    let worker_count = fleet.len();
    fleet.insert("observed".into(), json!(observed));
    fleet.insert("observed_reason".into(), json!(observed_reason));
    fleet.insert("observed_worker_count".into(), json!(worker_count));
    fleet.insert("watching".into(), json!(observed));
    Json(Value::Object(fleet)).into_response()
}

async fn watchdog_observation(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    let records = match list_workers(&state, &principal).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let now = timestamp_seconds();
    let open_anomaly_count: usize = records
        .iter()
        .map(|record| effective_open_anomalies(record, now).len())
        .sum();
    let observed = !records.is_empty();
    ok(json!({
        "observed": observed,
        "watching": observed,
        "observed_worker_count": records.len(),
        "observed_reason": if observed { "" } else { NO_WORKERS_REASON },
        "unresolved_anomaly_count": open_anomaly_count,
        "heartbeat_endpoint": "POST /api/supervision/heartbeat",
        "note": "Only workers that explicitly post heartbeats are monitored. Phoenix background loops are not reported as supervised workers.",
    }))
}

async fn list_anomalies(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<WorkerQuery>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    if query
        .worker_id
        .as_deref()
        .is_some_and(|worker| !valid_worker_id(worker))
    {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "worker_id is invalid");
    }
    let records = match list_workers(&state, &principal).await {
        Ok(records) => records,
        Err(response) => return response,
    };
    let worker_filter = query.worker_id.as_deref();
    let now = timestamp_seconds();
    let mut anomalies = Vec::new();
    for record in records {
        for anomaly in effective_open_anomalies(&record, now) {
            if worker_filter.is_none_or(|worker| anomaly["worker_id"].as_str() == Some(worker)) {
                anomalies.push(anomaly);
            }
        }
    }
    anomalies.sort_by(|left, right| {
        right["timestamp"]
            .as_f64()
            .unwrap_or_default()
            .total_cmp(&left["timestamp"].as_f64().unwrap_or_default())
    });
    Json(Value::Array(anomalies)).into_response()
}

async fn trigger_recovery(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<RecoverRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Write,
    ) {
        return response;
    }
    if !valid_worker_id(&body.worker_id)
        || body
            .successor_id
            .as_deref()
            .is_some_and(|id| !valid_worker_id(id))
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "worker_id or successor_id is invalid",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record_id = worker_record_id(&body.worker_id);
    let current = match ledger.get(WORKER, &record_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return not_found("supervised worker"),
        Err(error) => return map_error(error),
    };
    let mut next = current.body.clone();
    let mut anomalies = next["anomalies"].as_array().cloned().unwrap_or_default();
    if let Some(expired) = expired_lease_anomaly(&current, timestamp_seconds()) {
        anomalies.push(expired);
    }
    let active = anomalies.iter().rev().find(|row| row["state"] == "open");
    let suggested = active
        .and_then(|row| row["suggested_action"].as_str())
        .unwrap_or("hot_replace")
        .to_owned();
    let attempts = next["recoveries"].as_array().map(Vec::len).unwrap_or(0);
    let action = if body.successor_id.is_some() {
        "successor_handoff"
    } else {
        match attempts {
            0 => suggested.as_str(),
            1 => "restart",
            2 => "hot_replace",
            3 => "successor_handoff",
            _ => "escalate",
        }
    };
    // A recovery request is not evidence that a worker recovered. Keep open
    // anomalies open until a new heartbeat or an explicit verified resolution.
    let now = timestamp_seconds();
    let incident_id = new_id("recovery");
    let mut recoveries = next["recoveries"].as_array().cloned().unwrap_or_default();
    let recovery = json!({
        "incident_id": incident_id,
        "worker_id": body.worker_id,
        "action": action,
        "timestamp": now,
        "successor_id": body.successor_id,
        "restarted": false,
        "executed": false,
    });
    recoveries.push(recovery.clone());
    if recoveries.len() > MAX_RECOVERIES {
        recoveries.drain(..recoveries.len() - MAX_RECOVERIES);
    }
    next["anomalies"] = json!(anomalies);
    next["recoveries"] = json!(recoveries);
    next["status_override"] = Value::Null;
    let message = match action {
        "retry" => format!("Retry requested for worker {}; no process supervisor is wired.", body.worker_id),
        "restart" => format!("Worker {} restart requested; no runner is wired and no process was restarted.", body.worker_id),
        "hot_replace" => format!("Worker {} hot-replace is not implemented; no replacement or checkpoint rehydration was performed.", body.worker_id),
        "successor_handoff" => format!("Successor handoff requested for worker {}; no task or lease was transferred.", body.worker_id),
        _ => format!("Worker {} recovery request escalated; no executive dispatch is wired.", body.worker_id),
    };
    match ledger
        .put_and_append_event(
            WORKER,
            &record_id,
            "reporting",
            next,
            Some(current.version),
            "recovery_requested",
            recovery,
        )
        .await
    {
        Ok(_) => ok(json!({
            "incident_id": incident_id,
            "worker_id": body.worker_id,
            "action_executed": action,
            "status_message": message,
            "timestamp": now,
            "restarted": false,
        })),
        Err(error) => map_error(error),
    }
}

async fn adopt_orphans(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<AdoptRequest>,
) -> Response {
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        phoenix_security::identity::Resource::Runs,
        phoenix_security::identity::Action::Write,
    ) {
        return response;
    }
    if !valid_worker_id(&body.supervisor_id) {
        return crate::api_error(StatusCode::UNPROCESSABLE_ENTITY, "supervisor_id is invalid");
    }
    // Phoenix does not currently track worker parent/child relationships, so it cannot
    // truthfully claim to adopt anything. The response remains Alpha-shaped and explicit.
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let request_id = new_id("adoption");
    match ledger
        .put_and_append_event(
            "supervision_adoption",
            &request_id,
            "no_orphans_available",
            json!({
                "supervisor_id": body.supervisor_id,
                "adopted_worker_ids": [],
                "note": "Phoenix has no persisted worker parent/child relationships to adopt.",
            }),
            Some(0),
            "adoption_checked",
            json!({"supervisor_id": body.supervisor_id}),
        )
        .await
    {
        Ok(_) => ok(json!({
            "status": "orphans_adopted",
            "supervisor_id": body.supervisor_id,
            "adopted_worker_ids": [],
            "note": "No workers were adopted because Phoenix has no tracked orphan relationships.",
        })),
        Err(error) => map_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        effective_open_anomalies, fleet_status, frozen_progress, valid_worker_id, worker_record_id,
    };
    use phoenix_storage_surrealdb::capability_ledger::LedgerRecord;
    use serde_json::json;

    #[test]
    fn worker_ids_are_bounded_and_record_keys_do_not_expose_them() {
        assert!(valid_worker_id("worker-1"));
        assert!(!valid_worker_id("  "));
        assert!(!valid_worker_id(&"w".repeat(129)));
        assert!(!valid_worker_id("observed"));
        assert!(worker_record_id("worker/one").starts_with("worker_"));
        assert!(!worker_record_id("worker/one").contains('/'));
    }

    #[test]
    fn freeze_detection_requires_three_nonprogressing_active_heartbeats() {
        let rows = vec![
            json!({"worker_id":"w","task_id":"t","progress_percent":10.0,"artifacts_count":1,"step_index":2}),
            json!({"worker_id":"w","task_id":"t","progress_percent":10.0,"artifacts_count":1,"step_index":2}),
        ];
        assert!(frozen_progress(&rows).is_none());
        let mut rows = rows;
        rows.push(json!({"worker_id":"w","task_id":"t","progress_percent":10.0,"artifacts_count":1,"step_index":2}));
        assert_eq!(
            frozen_progress(&rows).unwrap()["anomaly_type"],
            "progress_frozen"
        );
        rows[2]["step_index"] = json!(3);
        assert!(frozen_progress(&rows).is_none());
    }

    #[test]
    fn fleet_status_discloses_expired_leases_and_overrides() {
        let record = LedgerRecord {
            collection: "supervision_worker".into(),
            record_id: "worker_hash".into(),
            owner_id: "owner".into(),
            state: "reporting".into(),
            version: 1,
            body: json!({
                "latest": {"worker_id":"w","timestamp":10.0,"lease_seconds":5.0,"task_id":"t","progress_percent":20.0},
                "anomalies": [],
                "status_override": null,
            }),
            created_at: String::new(),
            updated_at: String::new(),
        };
        assert_eq!(fleet_status(&record, 21.0)["status"], "failed");
        let anomalies = effective_open_anomalies(&record, 21.0);
        assert_eq!(anomalies.len(), 1);
        assert_eq!(anomalies[0]["anomaly_type"], "lease_expired");
        let mut overridden = record;
        overridden.body["status_override"] = json!("recovering");
        assert_eq!(fleet_status(&overridden, 21.0)["status"], "recovering");
    }
}
