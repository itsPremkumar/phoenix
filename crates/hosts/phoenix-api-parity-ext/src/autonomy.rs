use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, MAX_LIST_LIMIT};

use super::{
    bad, created, journal, ledger_for, load, map_error, new_id, ok, record_json, unprocessable,
};
use crate::AppState;

const REPORT: &str = "sentinel_report";
const SIGNAL: &str = "sentinel_signal";
const ESCALATION: &str = "sentinel_escalation";

/// The largest Sentinel read window the panel asks for
/// (`frontend/src/lib/sentinel.ts` `MAX_ANALYTICS_LIMIT`). A caller that asks
/// for more is refused with the bound instead of silently receiving less.
const MAX_SENTINEL_WINDOW: usize = 200;

/// The window used when the caller sends no `limit`: the caps these routes
/// returned before the query was honored, so a bare GET keeps its old size.
const DEFAULT_REPORT_WINDOW: usize = 100;
const DEFAULT_ESCALATION_WINDOW: usize = 200;

/// The panel bounds a resolution note at 2000 characters before sending; the
/// server enforces the same bound so a direct API caller cannot store an
/// unbounded note.
const RESOLUTION_NOTE_MAX_CHARS: usize = 2000;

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
    crate::routes::require_ledger!(ledger, &state, &principal);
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

async fn list_reports(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<SentinelListQuery>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let window = match sentinel_window(&query, DEFAULT_REPORT_WINDOW) {
        Ok(window) => window,
        Err(message) => return bad(message),
    };
    match sentinel_page(&ledger, REPORT, &window).await {
        Ok(page) => ok(page_body("reports", page, window.status)),
        Err(error) => map_error(error),
    }
}

async fn list_signals(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger.list(SIGNAL, None, 500).await {
        Ok(signals) => {
            let rows: Vec<Value> = signals.iter().map(record_json).collect();
            ok(json!({"signals": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn list_escalations(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<SentinelListQuery>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let window = match sentinel_window(&query, DEFAULT_ESCALATION_WINDOW) {
        Ok(window) => window,
        Err(message) => return bad(message),
    };
    match sentinel_page(&ledger, ESCALATION, &window).await {
        Ok(page) => ok(page_body("escalations", page, window.status)),
        Err(error) => map_error(error),
    }
}

/// The `limit`/`status` query the Sentinel panel sends to the list routes.
#[derive(Debug, Default, Deserialize)]
struct SentinelListQuery {
    limit: Option<usize>,
    status: Option<String>,
}

/// One validated Sentinel read: how many rows to return and which record
/// state to filter on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SentinelWindow {
    limit: usize,
    status: Option<String>,
}

/// Validates the query instead of silently clamping it: a `limit` the caller
/// did not get is a fact the response must state, not hide.
fn sentinel_window(
    query: &SentinelListQuery,
    default_limit: usize,
) -> Result<SentinelWindow, String> {
    let limit = query.limit.unwrap_or(default_limit);
    if !(1..=MAX_SENTINEL_WINDOW).contains(&limit) {
        return Err(format!(
            "`limit` must be between 1 and {MAX_SENTINEL_WINDOW} (got {limit})"
        ));
    }
    let status = query
        .status
        .as_deref()
        .map(str::trim)
        .filter(|status| !status.is_empty())
        .map(str::to_owned);
    Ok(SentinelWindow { limit, status })
}

/// One bounded read of a Sentinel collection.
struct SentinelPage {
    rows: Vec<Value>,
    /// Matching records in the ledger window (at most `MAX_LIST_LIMIT`).
    total: usize,
    /// False when the ledger window was exhausted, so `total` is a lower
    /// bound rather than the exact count.
    total_complete: bool,
    limit: usize,
}

impl SentinelPage {
    fn returned(&self) -> usize {
        self.rows.len()
    }

    /// True whenever this response may not hold every matching record.
    fn truncated(&self) -> bool {
        self.total > self.rows.len() || !self.total_complete
    }
}

/// Reads the collection with the status filter applied by the ledger, then
/// reports what was returned against what matched.
async fn sentinel_page(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    window: &SentinelWindow,
) -> Result<SentinelPage, phoenix_core::PhoenixError> {
    let records = ledger
        .list(collection, window.status.as_deref(), MAX_LIST_LIMIT)
        .await?;
    let total = records.len();
    let total_complete = total < MAX_LIST_LIMIT;
    let rows = records
        .into_iter()
        .take(window.limit)
        .map(|record| record_json(&record))
        .collect();
    Ok(SentinelPage {
        rows,
        total,
        total_complete,
        limit: window.limit,
    })
}

/// The list response: the rows plus the honest size of the read.
///
/// `total` counts the matching records the store returned (up to the ledger
/// window), `returned` is what this response holds, and `truncated` is true
/// whenever those differ or the window may have hidden more.
fn page_body(rows_key: &str, page: SentinelPage, status: Option<String>) -> Value {
    let returned = page.returned();
    let truncated = page.truncated();
    let mut body = json!({
        "count": returned,
        "total": page.total,
        "total_complete": page.total_complete,
        "returned": returned,
        "truncated": truncated,
        "limit": page.limit,
        "status": status,
    });
    body[rows_key] = Value::Array(page.rows);
    body
}

struct Signal {
    kind: &'static str,
    severity: &'static str,
    subject: String,
    detail: String,
}

async fn derive_signals(
    state: &AppState,
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<Vec<Signal>, phoenix_core::PhoenixError> {
    let mut signals = Vec::new();
    let now = crate::routes::iso_now();

    if let Some(repository) = state.scheduled_job_repository.as_ref() {
        let jobs =
            phoenix_storage_surrealdb::drain_scheduled_jobs(repository.as_ref(), None).await?;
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
        let records = ledger.list(collection, None, 200).await?;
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
        .await?;
    if !queued.is_empty() {
        signals.push(Signal {
            kind: "executor_missing",
            severity: "medium",
            subject: "multimodal_request".to_owned(),
            detail: format!("{} queued request(s) with no executor", queued.len()),
        });
    }

    let conversations = ledger.list("peer_conversation", None, 200).await?;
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

/// The only Sentinel pass this server runs: it observes and reports; it
/// repairs nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SentinelRunMode {
    ObserveOnly,
}

impl SentinelRunMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::ObserveOnly => "observe_only",
        }
    }
}

/// Reads the optional `{auto_heal}` flag the Sentinel panel sends.
///
/// `true` is refused, not ignored: this server has no repair/verify/revert
/// engine, so accepting the flag would let the caller read an observe-only
/// pass as a completed repair. The refusal names the mode this server runs.
fn sentinel_run_mode(body: Option<&Value>) -> Result<SentinelRunMode, String> {
    let auto_heal = match body.and_then(|body| body.get("auto_heal")) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(auto_heal)) => *auto_heal,
        Some(_) => return Err("`auto_heal` must be a boolean when supplied".to_owned()),
    };
    if auto_heal {
        return Err(
            "auto_heal is not implemented: this server runs observe-only Sentinel passes and performs no repair, verification or revert. Re-run with auto_heal=false."
                .to_owned(),
        );
    }
    Ok(SentinelRunMode::ObserveOnly)
}

async fn run_sentinel(
    State(state): State<AppState>,
    principal: Principal,
    body: Option<Json<Value>>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let mode = match sentinel_run_mode(body.as_ref().map(|Json(value)| value)) {
        Ok(mode) => mode,
        Err(message) => return unprocessable(message),
    };
    let signals = match derive_signals(&state, &ledger).await {
        Ok(signals) => signals,
        Err(error) => return map_error(error),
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
        "mode": mode.as_str(),
        "auto_heal": false,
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
    crate::routes::require_ledger!(ledger, &state, &principal);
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

/// Reads the optional operator note from a resolve request body.
///
/// An absent, `null` or blank note records no note; a non-string or an
/// over-long note is refused rather than dropped, because silently discarding
/// what the operator typed is the defect this guards.
fn resolution_note(body: &Value) -> Result<Option<String>, String> {
    match body.get("note") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(note)) => {
            let note = note.trim();
            if note.is_empty() {
                return Ok(None);
            }
            if note.chars().count() > RESOLUTION_NOTE_MAX_CHARS {
                return Err(format!(
                    "`note` must be at most {RESOLUTION_NOTE_MAX_CHARS} characters"
                ));
            }
            Ok(Some(note.to_owned()))
        }
        Some(_) => Err("`note` must be a string when supplied".to_owned()),
    }
}

async fn escalation_state_change(
    state: AppState,
    principal: Principal,
    escalation_id: String,
    next: &'static str,
    note: Option<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let escalation = match load(&ledger, ESCALATION, &escalation_id).await {
        Ok(escalation) => escalation,
        Err(response) => return response,
    };
    if escalation.state == "resolved" {
        return bad("a resolved escalation cannot change state");
    }
    let now = crate::routes::iso_now();
    let mut body = escalation.body.clone();
    body["state"] = json!(next);
    body["updated_at"] = json!(now);
    if let Some(note) = note.as_deref() {
        body["resolution_note"] = json!(note);
        body["resolved_at"] = json!(now);
    }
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
            let event = match note.as_deref() {
                Some(note) => json!({"state": next, "resolution_note": note}),
                None => json!({"state": next}),
            };
            let _ = journal(
                &ledger,
                ESCALATION,
                &escalation_id,
                "escalation_updated",
                event,
            )
            .await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn acknowledge(
    State(state): State<AppState>,
    principal: Principal,
    Path(escalation_id): Path<String>,
) -> Response {
    escalation_state_change(state, principal, escalation_id, "acknowledged", None).await
}

async fn resolve(
    State(state): State<AppState>,
    principal: Principal,
    Path(escalation_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let note = match resolution_note(&body) {
        Ok(note) => note,
        Err(message) => return bad(message),
    };
    escalation_state_change(state, principal, escalation_id, "resolved", note).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_without_a_flag_is_observe_only() {
        assert_eq!(sentinel_run_mode(None), Ok(SentinelRunMode::ObserveOnly));
        assert_eq!(
            sentinel_run_mode(Some(&json!({}))),
            Ok(SentinelRunMode::ObserveOnly)
        );
        assert_eq!(
            sentinel_run_mode(Some(&json!({"auto_heal": false}))),
            Ok(SentinelRunMode::ObserveOnly)
        );
        assert_eq!(
            sentinel_run_mode(Some(&json!({"auto_heal": null}))),
            Ok(SentinelRunMode::ObserveOnly)
        );
        assert_eq!(SentinelRunMode::ObserveOnly.as_str(), "observe_only");
    }

    #[test]
    fn a_repair_claim_is_refused_instead_of_silently_downgraded() {
        let refusal = sentinel_run_mode(Some(&json!({"auto_heal": true})))
            .expect_err("auto_heal=true must be refused, not run as an observe-only pass");
        assert!(refusal.contains("not implemented"), "{refusal}");
        assert!(refusal.contains("no repair"), "{refusal}");
        assert!(
            refusal.contains("auto_heal=false"),
            "the refusal must name the mode that does run: {refusal}"
        );
    }

    #[test]
    fn a_non_boolean_flag_is_named_not_coerced() {
        let refusal = sentinel_run_mode(Some(&json!({"auto_heal": "yes"})))
            .expect_err("a string flag must be refused");
        assert!(
            refusal.contains("`auto_heal` must be a boolean"),
            "{refusal}"
        );
    }

    #[test]
    fn the_window_keeps_the_historical_defaults_and_accepts_the_bounds() {
        let empty = SentinelListQuery::default();
        assert_eq!(
            sentinel_window(&empty, DEFAULT_REPORT_WINDOW),
            Ok(SentinelWindow {
                limit: 100,
                status: None
            })
        );
        assert_eq!(
            sentinel_window(&empty, DEFAULT_ESCALATION_WINDOW),
            Ok(SentinelWindow {
                limit: 200,
                status: None
            })
        );
        for limit in [1, MAX_SENTINEL_WINDOW] {
            let query = SentinelListQuery {
                limit: Some(limit),
                status: None,
            };
            assert_eq!(
                sentinel_window(&query, DEFAULT_REPORT_WINDOW),
                Ok(SentinelWindow {
                    limit,
                    status: None
                })
            );
        }
    }

    #[test]
    fn an_out_of_range_limit_is_refused_with_the_bound() {
        for limit in [0, MAX_SENTINEL_WINDOW + 1] {
            let query = SentinelListQuery {
                limit: Some(limit),
                status: None,
            };
            let refusal = sentinel_window(&query, DEFAULT_REPORT_WINDOW)
                .expect_err("an out-of-range limit must be refused");
            assert!(refusal.contains("between 1 and 200"), "{refusal}");
            assert!(refusal.contains(&limit.to_string()), "{refusal}");
        }
    }

    #[test]
    fn the_status_filter_is_trimmed_and_a_blank_one_is_absent() {
        let query = SentinelListQuery {
            limit: None,
            status: Some("  open  ".to_owned()),
        };
        assert_eq!(
            sentinel_window(&query, DEFAULT_ESCALATION_WINDOW).map(|window| window.status),
            Ok(Some("open".to_owned()))
        );
        for status in ["", "   "] {
            let query = SentinelListQuery {
                limit: None,
                status: Some(status.to_owned()),
            };
            assert_eq!(
                sentinel_window(&query, DEFAULT_ESCALATION_WINDOW).map(|window| window.status),
                Ok(None)
            );
        }
    }

    fn page(total: usize, rows: usize, total_complete: bool) -> SentinelPage {
        SentinelPage {
            rows: (0..rows)
                .map(|index| json!({"id": format!("row_{index}")}))
                .collect(),
            total,
            total_complete,
            limit: 2,
        }
    }

    #[test]
    fn a_short_page_is_not_truncated() {
        let body = page_body("reports", page(2, 2, true), Some("completed".to_owned()));
        assert_eq!(body["reports"].as_array().map(Vec::len), Some(2));
        assert_eq!(body["count"], json!(2));
        assert_eq!(body["total"], json!(2));
        assert_eq!(body["returned"], json!(2));
        assert_eq!(body["truncated"], json!(false));
        assert_eq!(body["total_complete"], json!(true));
        assert_eq!(body["limit"], json!(2));
        assert_eq!(body["status"], json!("completed"));
    }

    #[test]
    fn a_page_smaller_than_the_total_is_declared_truncated() {
        let body = page_body("escalations", page(3, 2, true), None);
        assert_eq!(body["escalations"].as_array().map(Vec::len), Some(2));
        assert_eq!(body["total"], json!(3));
        assert_eq!(body["returned"], json!(2));
        assert_eq!(body["truncated"], json!(true));
        assert_eq!(body["status"], Value::Null);
    }

    #[test]
    fn a_saturated_ledger_window_is_declared_incomplete() {
        let body = page_body("escalations", page(MAX_LIST_LIMIT, 200, false), None);
        assert_eq!(body["total"], json!(MAX_LIST_LIMIT));
        assert_eq!(body["total_complete"], json!(false));
        assert_eq!(
            body["truncated"],
            json!(true),
            "an exhausted scan window may hide records, so it is never a complete read"
        );
    }

    #[test]
    fn a_resolution_note_is_optional_trimmed_and_bounded() {
        assert_eq!(resolution_note(&json!({})), Ok(None));
        assert_eq!(resolution_note(&json!({"note": null})), Ok(None));
        assert_eq!(resolution_note(&json!({"note": "   "})), Ok(None));
        assert_eq!(
            resolution_note(&json!({"note": "  Restarted the worker.  "})),
            Ok(Some("Restarted the worker.".to_owned()))
        );
        let exact = "x".repeat(RESOLUTION_NOTE_MAX_CHARS);
        assert_eq!(
            resolution_note(&json!({"note": exact})),
            Ok(Some("x".repeat(RESOLUTION_NOTE_MAX_CHARS)))
        );
    }

    #[test]
    fn an_invalid_resolution_note_is_refused_not_dropped() {
        let over_long = "x".repeat(RESOLUTION_NOTE_MAX_CHARS + 1);
        let refusal = resolution_note(&json!({"note": over_long}))
            .expect_err("an over-long note must be refused");
        assert!(refusal.contains("at most 2000"), "{refusal}");
        let refusal =
            resolution_note(&json!({"note": 7})).expect_err("a non-string note must be refused");
        assert!(refusal.contains("must be a string"), "{refusal}");
    }
}
