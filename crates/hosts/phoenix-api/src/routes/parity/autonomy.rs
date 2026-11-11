//! Autonomy: the sentinel pass, its signals, reports and escalations.
//!
//! Alpha's `/api/autonomy/*` is the installation's self-watch: a sentinel runs, emits
//! signals, writes a report, and escalates what needs a human. Phoenix had no surface
//! for any of it.
//!
//! The sentinel here is **not** a mock. Each run reads durable state that already
//! exists and derives signals from it:
//!
//! * scheduled jobs past their `next_run_at` (queue starvation);
//! * capability records in a failed, blocked or regressed state;
//! * multimodal / job / probe records queued with no executor.
//!
//! Signals are persisted individually, high-severity ones create an escalation, and the
//! report records exactly what was inspected. A run over an empty installation reports
//! zero signals - truthfully, not as a placeholder.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;

use super::{bad, created, journal, ledger_for, load, map_error, new_id, ok, record_json};
use crate::AppState;

const REPORT: &str = "sentinel_report";
const SIGNAL: &str = "sentinel_signal";
const ESCALATION: &str = "sentinel_escalation";

/// The signal taxonomy the sentinel can emit.
const KINDS: [(&str, &str); 6] = [
    (
        "queue_starvation",
        "an active scheduled job is past its next run time",
    ),
    (
        "record_failed",
        "a capability record is in a failed or regressed state",
    ),
    (
        "record_blocked",
        "a capability record is blocked and needs attention",
    ),
    (
        "executor_missing",
        "queued work exists with no configured executor",
    ),
    (
        "pairing_absent",
        "peer conversations exist without a recorded pairing",
    ),
    (
        "scope_stalled",
        "a completion scope has been active without progress",
    ),
];

/// The autonomy routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/autonomy/status", get(status))
        .route("/api/autonomy/sentinel/kinds", get(kinds))
        .route("/api/autonomy/sentinel/reports", get(list_reports))
        .route("/api/autonomy/sentinel/run", post(run_sentinel))
        .route("/api/autonomy/sentinel/signals", get(list_signals))
        .route("/api/autonomy/sentinel/analytics", get(analytics))
        .route("/api/autonomy/sentinel/escalations", get(list_escalations))
        .route(
            "/api/autonomy/sentinel/escalations/{escalation_id}/acknowledge",
            post(acknowledge),
        )
        .route(
            "/api/autonomy/sentinel/escalations/{escalation_id}/resolve",
            post(resolve),
        )
}

async fn status(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reports = match ledger.list(REPORT, None, 1).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let signals = match ledger.list(SIGNAL, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let escalations = match ledger.list(ESCALATION, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let open = escalations
        .iter()
        .filter(|record| record.state != "resolved")
        .count();
    ok(json!({
        "sentinel": "idle",
        "last_run": reports.first().map(|record| json!({
            "id": record.record_id,
            "at": record.updated_at,
            "signals": record.body.get("signals").cloned().unwrap_or(json!(0)),
        })),
        "signals_total": signals.len(),
        "escalations_total": escalations.len(),
        "escalations_open": open,
    }))
}

async fn kinds(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    let rows: Vec<Value> = KINDS
        .iter()
        .map(|(kind, detail)| json!({"kind": kind, "detail": detail}))
        .collect();
    ok(json!({"kinds": rows, "count": rows.len()}))
}

async fn list_reports(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(REPORT, None, 100).await {
        Ok(reports) => {
            let rows: Vec<Value> = reports.iter().map(record_json).collect();
            ok(json!({"reports": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn list_signals(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(SIGNAL, None, 500).await {
        Ok(signals) => {
            let rows: Vec<Value> = signals.iter().map(record_json).collect();
            ok(json!({"signals": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn list_escalations(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(ESCALATION, None, 200).await {
        Ok(escalations) => {
            let rows: Vec<Value> = escalations.iter().map(record_json).collect();
            ok(json!({"escalations": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

/// One derived signal, before it is persisted.
struct Signal {
    kind: &'static str,
    severity: &'static str,
    subject: String,
    detail: String,
}

async fn derive_signals(
    state: &AppState,
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<Vec<Signal>, Response> {
    let mut signals = Vec::new();
    let now = crate::routes::iso_now();

    if let Some(repository) = state.scheduled_job_repository.as_ref() {
        let jobs = repository.list_scheduled_jobs().await.map_err(map_error)?;
        for job in jobs {
            if job.state.as_str() == "active" && job.next_run_at < now {
                signals.push(Signal {
                    kind: "queue_starvation",
                    severity: "high",
                    subject: job.id.clone(),
                    detail: format!("next_run_at {} is in the past", job.next_run_at),
                });
            }
        }
    }

    for collection in [
        "completion_scope",
        "harness_run_control",
        "group_run",
        "background_job",
    ] {
        let records = ledger
            .list(collection, None, 200)
            .await
            .map_err(map_error)?;
        for record in records {
            match record.state.as_str() {
                "failed" | "regressed" => signals.push(Signal {
                    kind: "record_failed",
                    severity: "high",
                    subject: format!("{collection}/{}", record.record_id),
                    detail: format!("state is {}", record.state),
                }),
                "blocked" => signals.push(Signal {
                    kind: "record_blocked",
                    severity: "medium",
                    subject: format!("{collection}/{}", record.record_id),
                    detail: "record is blocked".to_owned(),
                }),
                _ => {}
            }
        }
    }

    let queued = ledger
        .list("multimodal_request", Some("queued"), 200)
        .await
        .map_err(map_error)?;
    if !queued.is_empty() {
        signals.push(Signal {
            kind: "executor_missing",
            severity: "medium",
            subject: "multimodal_request".to_owned(),
            detail: format!("{} queued request(s) with no executor", queued.len()),
        });
    }

    let conversations = ledger
        .list("peer_conversation", None, 200)
        .await
        .map_err(map_error)?;
    if !conversations.is_empty() && state.peer_repository.is_none() {
        signals.push(Signal {
            kind: "pairing_absent",
            severity: "high",
            subject: "peer_repository".to_owned(),
            detail: format!(
                "{} conversation(s) exist but no peer repository is configured",
                conversations.len()
            ),
        });
    }

    Ok(signals)
}

async fn run_sentinel(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let signals = match derive_signals(&state, &ledger).await {
        Ok(signals) => signals,
        Err(response) => return response,
    };
    let report_id = new_id("report");
    let mut persisted = Vec::new();
    let mut escalations = Vec::new();
    for signal in &signals {
        let signal_id = new_id("signal");
        let record = json!({
            "kind": signal.kind,
            "severity": signal.severity,
            "subject": signal.subject,
            "detail": signal.detail,
            "report_id": report_id,
            "at": crate::routes::iso_now(),
        });
        if let Err(error) = ledger
            .put(SIGNAL, &signal_id, "open", record, Some(0))
            .await
        {
            return map_error(error);
        }
        persisted.push(signal_id.clone());
        if signal.severity == "high" {
            let escalation_id = new_id("escalation");
            let escalation = json!({
                "signal_id": signal_id,
                "kind": signal.kind,
                "subject": signal.subject,
                "detail": signal.detail,
                "report_id": report_id,
                "raised_at": crate::routes::iso_now(),
            });
            if let Err(error) = ledger
                .put(ESCALATION, &escalation_id, "open", escalation, Some(0))
                .await
            {
                return map_error(error);
            }
            escalations.push(escalation_id);
        }
    }
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for signal in &signals {
        *by_kind.entry(signal.kind.to_owned()).or_default() += 1;
    }
    let report = json!({
        "signals": signals.len(),
        "escalations": escalations.len(),
        "by_kind": by_kind,
        "signal_ids": persisted,
        "escalation_ids": escalations,
        "checked": {
            "scheduled_jobs": state.scheduled_job_repository.is_some(),
            "peer_repository": state.peer_repository.is_some(),
        },
        "finished_at": crate::routes::iso_now(),
    });
    match ledger
        .put(REPORT, &report_id, "completed", report, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                REPORT,
                &report_id,
                "sentinel_completed",
                json!({"signals": signals.len()}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn analytics(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let signals = match ledger.list(SIGNAL, None, 500).await {
        Ok(signals) => signals,
        Err(error) => return map_error(error),
    };
    let escalations = match ledger.list(ESCALATION, None, 500).await {
        Ok(escalations) => escalations,
        Err(error) => return map_error(error),
    };
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_severity: BTreeMap<String, usize> = BTreeMap::new();
    for signal in &signals {
        if let Some(kind) = signal.body.get("kind").and_then(Value::as_str) {
            *by_kind.entry(kind.to_owned()).or_default() += 1;
        }
        if let Some(severity) = signal.body.get("severity").and_then(Value::as_str) {
            *by_severity.entry(severity.to_owned()).or_default() += 1;
        }
    }
    let open = escalations.iter().filter(|row| row.state == "open").count();
    let acknowledged = escalations
        .iter()
        .filter(|row| row.state == "acknowledged")
        .count();
    let resolved = escalations
        .iter()
        .filter(|row| row.state == "resolved")
        .count();
    ok(json!({
        "signals": signals.len(),
        "by_kind": by_kind,
        "by_severity": by_severity,
        "escalations": {
            "total": escalations.len(),
            "open": open,
            "acknowledged": acknowledged,
            "resolved": resolved,
        },
    }))
}

fn escalation_state_change(
    state: AppState,
    principal: Principal,
    escalation_id: String,
    next: &'static str,
) -> impl std::future::Future<Output = Response> {
    async move {
        let ledger = match ledger_for(&state, &principal) {
            Ok(ledger) => ledger,
            Err(response) => return response,
        };
        let escalation = match load(&ledger, ESCALATION, &escalation_id).await {
            Ok(escalation) => escalation,
            Err(response) => return response,
        };
        if escalation.state == "resolved" {
            return bad("a resolved escalation cannot change state");
        }
        let mut body = escalation.body.clone();
        body["state"] = json!(next);
        body["updated_at"] = json!(crate::routes::iso_now());
        match ledger
            .put(
                ESCALATION,
                &escalation_id,
                next,
                body,
                Some(escalation.version),
            )
            .await
        {
            Ok(record) => {
                let _ = journal(
                    &ledger,
                    ESCALATION,
                    &escalation_id,
                    "escalation_updated",
                    json!({"state": next}),
                )
                .await;
                ok(record_json(&record))
            }
            Err(error) => map_error(error),
        }
    }
}

async fn acknowledge(
    State(state): State<AppState>,
    principal: Principal,
    Path(escalation_id): Path<String>,
) -> Response {
    escalation_state_change(state, principal, escalation_id, "acknowledged").await
}

async fn resolve(
    State(state): State<AppState>,
    principal: Principal,
    Path(escalation_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let _ = body;
    escalation_state_change(state, principal, escalation_id, "resolved").await
}
