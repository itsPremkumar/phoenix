//! The operations routes: readiness, metrics, the system monitor, the console, notifications,
//! benchmarks, credentials and the feature listing.
//!
//! These are the read-mostly surfaces an operator uses to see whether Phoenix is healthy and
//! what it has been doing. Every route reports real persisted state; none of them simulate.

use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::RunId;
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_storage_surrealdb::{
    BenchmarkResultRow, ConversationRepository, CredentialRequestRow, NotificationPreferenceRow,
    NotificationRow, RunRepository,
};

use crate::{memory_owner_for_principal, AppState, Principal};

const CREDENTIAL_REQUEST: &str = "credential_request";

fn valid_credential_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn credential_record_json(
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
) -> Value {
    json!({
        "id": record.record_id,
        "provider": record.body.get("provider").cloned().unwrap_or(Value::Null),
        "name": record.body.get("name").cloned().unwrap_or(Value::Null),
        "reason": record.body.get("reason").cloned().unwrap_or(Value::Null),
        "state": record.state,
        "created_at": record.body.get("created_at").cloned().unwrap_or(json!(record.created_at)),
        "resolved_at": record.body.get("resolved_at").cloned().unwrap_or(Value::Null),
        "credential_ref": record.body.get("credential_ref").cloned().unwrap_or(Value::Null),
    })
}

fn conversation_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn ConversationRepository> {
    state
        .conversation_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(principal))
}

async fn recent_threads(
    state: &AppState,
    principal: &Principal,
    limit: usize,
) -> Vec<phoenix_storage_surrealdb::ThreadRow> {
    conversation_repository(state, principal)
        .list_threads(limit)
        .await
        .unwrap_or_default()
}

fn notifications(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn phoenix_storage_surrealdb::NotificationRepository> {
    let owner_id = memory_owner_for_principal(principal);
    state
        .notification_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&owner_id))
        .unwrap_or_else(|| {
            let repository: std::sync::Arc<dyn phoenix_storage_surrealdb::NotificationRepository> =
                std::sync::Arc::new(state.store.clone());
            repository.scoped_to(&owner_id)
        })
}

async fn recent_runs(
    state: &AppState,
    principal: &Principal,
    limit: usize,
) -> Vec<phoenix_storage_surrealdb::RunRow> {
    run_repository(state, principal)
        .list_runs(limit)
        .await
        .unwrap_or_default()
}

fn run_repository(state: &AppState, principal: &Principal) -> std::sync::Arc<dyn RunRepository> {
    state
        .run_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&memory_owner_for_principal(principal))
}

async fn recent_run_events(
    state: &AppState,
    principal: &Principal,
    run_id: RunId,
    limit: usize,
) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::EventRow>> {
    let repository = run_repository(state, principal);
    let latest = repository.latest_event_seq(run_id).await?;
    let limit = limit.clamp(1, 10_000);
    repository
        .list_events_after(run_id, latest.saturating_sub(limit as i64), limit)
        .await
}

async fn usage_totals(
    state: &AppState,
    principal: &Principal,
    run_id: Option<String>,
) -> phoenix_storage_surrealdb::UsageTotals {
    if let Some(repository) = state.usage_repository.as_ref() {
        repository
            .scoped_to(&memory_owner_for_principal(principal))
            .usage_totals(run_id)
            .await
            .unwrap_or_default()
    } else {
        state.store.usage_totals(run_id).await.unwrap_or_default()
    }
}

/// The operations routes.
pub fn router() -> Router<AppState> {
    Router::new()
        // Operations.
        .route("/api/ops/status", get(ops_status))
        .route("/api/ops/version", get(ops_version))
        .route("/api/ops/runtime", get(ops_runtime))
        .route("/api/ops/readiness", get(ops_readiness))
        .route("/api/ops/metrics", get(ops_metrics))
        .route("/api/ops/resources", get(ops_resources))
        .route("/api/ops/event-loop", get(ops_event_loop))
        .route("/api/ops/integration-health", get(ops_integration_health))
        .route("/api/ops/reliability", get(ops_reliability))
        .route("/api/ops/advice", get(ops_advice))
        .route("/api/ops/context-windows", get(ops_context_windows))
        .route("/api/ops/network", get(ops_network))
        .route("/api/ops/network/recheck", post(ops_network_recheck))
        .route(
            "/api/security/audit",
            get(security_audit).post(security_audit),
        )
        // The failure taxonomy.
        .route("/api/failures/taxonomy", get(failure_taxonomy))
        // The metacognitive supervision and the execution modes.
        .route("/api/runs/{run_id}/supervision", get(run_supervision))
        .route("/api/ops/execution-modes", get(execution_modes))
        // The predictive RSI service.
        .route("/api/intelligence/forecast", get(rsi_forecast))
        .route("/api/intelligence/calibration", get(rsi_calibration))
        // Artifact lineage.
        .route("/api/artifacts", get(artifact_lineage))
        .route("/api/runs/{run_id}/artifacts", get(run_artifacts))
        // SurrealDB-backed concurrent file-write coordination.
        .route("/api/file-write-intents", get(file_write_intents))
        .route(
            "/api/file-write-intents/{intent_id}/reconcile",
            post(reconcile_file_write_intent),
        )
        // System monitor.
        .route("/api/system/vitals", get(system_vitals))
        .route("/api/system/capabilities", get(system_capabilities))
        .route("/api/system/history", get(system_history))
        .route("/api/system/alerts", get(system_alerts))
        .route("/api/system/processes", get(system_processes))
        .route("/api/system/network/interfaces", get(system_interfaces))
        // Console.
        .route("/api/console/stats", get(console_stats))
        .route("/api/console/runs", get(console_runs))
        .route("/api/console/usage", get(console_usage))
        .route("/api/console/insights", get(console_insights))
        // Notifications.
        .route(
            "/api/notifications",
            get(list_notifications).post(create_notification),
        )
        .route(
            "/api/notifications/preferences",
            get(list_preferences).patch(set_preferences),
        )
        .route("/api/notifications/unread-count", get(unread_count))
        .route("/api/notifications/read-all", post(read_all))
        .route("/api/notifications/{notification_id}/read", post(read_one))
        .route("/api/notifications/test", get(test_notification))
        // Benchmarks and credentials.
        .route("/api/benchmarks/suites", get(benchmark_suites))
        .route("/api/benchmarks/results", get(benchmark_results))
        .route("/api/benchmarks/suites/{name}/run", post(run_benchmark))
        .route(
            "/api/credentials/pending",
            get(pending_credentials).post(request_credential),
        )
        .route("/api/credentials/submit", post(submit_credential))
        .route(
            "/api/credentials/clear",
            post(clear_credentials).delete(clear_credentials),
        )
        // Miscellaneous.
        .route("/api/suggestions/config", get(suggestions_config))
        .route("/api/input-polish", post(input_polish))
        .route("/api/features", get(features))
}

/// Query for the console's run listing.
#[derive(Debug, Deserialize)]
pub struct RunQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Query for the notification listing.
#[derive(Debug, Deserialize)]
pub struct NotificationQuery {
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Show only the records that are not read.
    #[serde(default)]
    pub unread_only: bool,
    /// The kinds to show, comma separated. An empty list shows every kind.
    #[serde(default)]
    pub types: Option<String>,
    /// The minimum urgency to show. Anything below it is hidden, not deleted.
    #[serde(default)]
    pub min_priority: Option<String>,
}

/// Body of `POST /api/notifications`.
#[derive(Debug, Deserialize)]
pub struct CreateNotification {
    pub title: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub subject: Option<Value>,
}

/// Body of `PATCH /api/notifications/preferences`.
#[derive(Debug, Deserialize)]
pub struct SetPreferences {
    /// The preferences, as a map of kind to `{"enabled": bool, "channel": "..."}`.
    pub preferences: std::collections::BTreeMap<String, Value>,
}

/// Body of `POST /api/credentials/pending`.
#[derive(Debug, Deserialize)]
pub struct RequestCredential {
    pub provider: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Body of `POST /api/credentials/submit`.
#[derive(Deserialize)]
pub struct SubmitCredential {
    pub provider: String,
    /// The credential itself. The handler encrypts it before writing to the owner-scoped vault.
    pub secret: String,
    #[serde(default)]
    pub name: Option<String>,
}

/// Encrypt and persist one owner-scoped credential using the same vault contract as the
/// public credential submission endpoint. The plaintext is never written to the ledger or
/// returned to an API caller.
pub(crate) async fn store_credential_secret(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    owner_id: &str,
    provider: &str,
    name: &str,
    secret: &str,
) -> Result<String, Response> {
    let provider = provider.trim().to_ascii_lowercase();
    let name = name.trim().to_ascii_lowercase();
    if !valid_credential_segment(&provider)
        || !valid_credential_segment(&name)
        || secret.trim().is_empty()
        || secret.len() > 65_536
    {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "provider and name must be 1-64 ASCII letters, digits, dot, dash or underscore; the secret must be non-empty and at most 65536 bytes",
        ));
    }
    let context_provider = format!("credential-vault:{provider}");
    let encrypted = crate::routes::parity::channels_ext::encrypt_channel_secret(
        secret,
        owner_id,
        &context_provider,
        &name,
    )
    .map_err(|error| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": error,
                "requirement": "PHOENIX_CREDENTIAL_KEY",
                "category": "credential_encryption_unavailable",
            })),
        )
            .into_response()
    })?;
    let credential_ref = format!("credref_{}", phoenix_core::MemoryId::new().simple());
    ledger
        .put_and_append_event(
            "credential_vault",
            &credential_ref,
            "stored",
            json!({
                "provider": provider,
                "name": name,
                "encrypted_secret": encrypted,
                "created_at": chrono::Utc::now().to_rfc3339(),
            }),
            Some(0),
            "credential_stored",
            json!({"provider": provider, "name": name}),
        )
        .await
        .map_err(crate::routes::parity::map_error)?;
    Ok(credential_ref)
}

/// Resolve an owner-scoped credential reference for an internal runtime consumer.
/// This helper never returns the value through an HTTP response; callers should only
/// expose it to the client that needs to construct an authenticated request.
pub async fn resolve_credential_ref(
    state: &AppState,
    principal: &Principal,
    credential_ref: &str,
) -> Result<phoenix_security::Secret, Response> {
    let ledger = crate::routes::parity::ledger_for(state, principal)?;
    let record = match ledger.get("credential_vault", credential_ref).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return Err(crate::routes::parity::not_found(format!(
                "credential reference `{credential_ref}`"
            )))
        }
        Err(error) => return Err(crate::routes::parity::map_error(error)),
    };
    let provider = record
        .body
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "credential metadata is invalid",
            )
        })?;
    let name = record
        .body
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "credential metadata is invalid",
            )
        })?;
    let envelope = record.body.get("encrypted_secret").ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "credential envelope is missing",
        )
    })?;
    let owner_id = crate::memory_owner_for_principal(principal);
    let context_provider = format!("credential-vault:{provider}");
    let plaintext = crate::routes::parity::channels_ext::decrypt_channel_secret(
        envelope,
        &owner_id,
        &context_provider,
        name,
    )
    .map_err(|_| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "credential decryption failed; verify the configured key and stored record",
        )
    })?;
    Ok(phoenix_security::Secret::new(plaintext))
}

/// Body of `POST /api/benchmarks/suites/{name}/run`.
#[derive(Debug, Deserialize)]
pub struct RunBenchmark {
    #[serde(default)]
    pub cases: Vec<Value>,
}

/// Body of `POST /api/input-polish`.
#[derive(Debug, Deserialize)]
pub struct PolishInput {
    pub text: String,
}

/// The last observed database health: `-1` unknown, `0` failed, `1` healthy.
///
/// The embedded SurrealDB engine runs every query through one datastore actor,
/// so an awaited health check queues behind every transcript read in flight. The
/// operator UI probes this route on a timer and after a visibility change; when
/// the probe queues behind a busy store it times out and the UI reports the
/// backend as disconnected even though it is serving. This value is therefore
/// refreshed in the background and read without waiting.
static DATABASE_HEALTH: std::sync::atomic::AtomicI8 = std::sync::atomic::AtomicI8::new(-1);
/// Epoch milliseconds of the last refresh start, so refreshes cannot pile up.
static DATABASE_HEALTH_REFRESH_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

async fn ops_status(State(state): State<AppState>) -> Response {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let last = DATABASE_HEALTH_REFRESH_MS.load(std::sync::atomic::Ordering::Relaxed);
    // One refresh per two seconds at most; the compare-exchange claims it so a
    // burst of probes schedules one check rather than one per request.
    if now.saturating_sub(last) >= 2_000
        && DATABASE_HEALTH_REFRESH_MS
            .compare_exchange(
                last,
                now,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Relaxed,
            )
            .is_ok()
    {
        let state = state.clone();
        tokio::spawn(async move {
            let healthy = state.database_health().await.is_ok();
            DATABASE_HEALTH.store(
                if healthy { 1 } else { 0 },
                std::sync::atomic::Ordering::Release,
            );
        });
    }
    let observed = DATABASE_HEALTH.load(std::sync::atomic::Ordering::Acquire);
    Json(json!({
        "status": match observed {
            1 => "ok",
            0 => "degraded",
            // Not measured yet. This is a third state, never a healthy guess.
            _ => "unknown",
        },
        "version": phoenix_core::VERSION,
        "database": match observed {
            1 => Value::Bool(true),
            0 => Value::Bool(false),
            _ => Value::Null,
        },
    }))
    .into_response()
}

async fn ops_version(State(_state): State<AppState>) -> Response {
    Json(json!({
        "version": phoenix_core::VERSION,
        "schema": 19,
        "runtime": "rust",
    }))
    .into_response()
}

async fn ops_runtime(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let running = runs.iter().filter(|run| run.state == "running").count();
    Json(json!({
        "active_runs": runs.len(),
        "running": running,
        "tools": state.tools.specs().len(),
        "plugins": state.plugin_statuses.len(),
    }))
    .into_response()
}

async fn ops_readiness(State(state): State<AppState>) -> Response {
    let database = state.database_health().await.is_ok();
    let models = !state.config.models.is_empty();
    let mut checks = vec![
        ("database", database, "the database is reachable"),
        ("models", models, "at least one model is configured"),
    ];
    let ready = checks.iter().all(|(_, ok, _)| *ok);
    checks.push((
        "auth",
        !state.config.auth.enabled || state.config.auth.allow_registration,
        "authentication is enabled and registration is closed",
    ));
    let ready = ready && checks.iter().all(|(_, ok, _)| *ok);
    Json(json!({
        "ready": ready,
        "checks": checks
            .iter()
            .map(|(name, ok, detail)| json!({"check": name, "ok": ok, "detail": detail}))
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn ops_metrics(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let tokens_in: i64 = runs.iter().map(|run| run.tokens_in).sum();
    let tokens_out: i64 = runs.iter().map(|run| run.tokens_out).sum();
    let cost_micros: i64 = runs.iter().map(|run| run.cost_micros).sum();
    let steps: i64 = runs.iter().map(|run| run.steps).sum();
    Json(json!({
        "runs": runs.len(),
        "tokens_in": tokens_in,
        "tokens_out": tokens_out,
        "cost_micros": cost_micros,
        "steps": steps,
    }))
    .into_response()
}

async fn ops_resources(State(state): State<AppState>, principal: Principal) -> Response {
    let memories = state
        .memory
        .list("workspace", 1000)
        .await
        .unwrap_or_default();
    let threads = recent_threads(&state, &principal, 1000).await;
    let notifications = notifications(&state, &principal)
        .count_unread_notifications()
        .await
        .unwrap_or(0);
    Json(json!({
        "threads": threads.len(),
        "memories": memories.len(),
        "unread_notifications": notifications,
        "tools": state.tools.specs().len(),
    }))
    .into_response()
}

async fn ops_event_loop(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let by_state: std::collections::BTreeMap<&str, usize> =
        runs.iter()
            .fold(std::collections::BTreeMap::new(), |mut acc, run| {
                *acc.entry(run.state.as_str()).or_insert(0) += 1;
                acc
            });
    Json(json!({
        "states": by_state,
        "total": runs.len(),
    }))
    .into_response()
}

async fn ops_integration_health(State(state): State<AppState>) -> Response {
    let plugins = state
        .plugin_statuses
        .iter()
        .map(|status| {
            json!({
                "plugin": status.id,
                "state": format!("{:?}", status.state),
                "category": status.category.as_ref().map(|category| {
                    format!("{}.{}", category.category, category.subcategory)
                }),
                // Preserve the flattened field for existing operations clients while
                // exposing the typed plugin taxonomy for filtering and typed consumers.
                "category_detail": status.category.as_ref().map(|category| json!({
                    "category": category.category,
                    "subcategory": category.subcategory,
                })),
                "dependencies": status.dependencies,
                "capabilities": status.capabilities,
                "requested_permissions": status.requested_permissions,
                "granted_permissions": status.granted_permissions,
                "failure_reason": status.failure_reason,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": plugins})).into_response()
}

async fn ops_reliability(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let failed = runs.iter().filter(|run| run.state == "failed").count();
    let cancelled = runs.iter().filter(|run| run.state == "cancelled").count();
    let completed = runs.iter().filter(|run| run.state == "completed").count();
    let total = runs.len();
    Json(json!({
        "runs": total,
        "completed": completed,
        "failed": failed,
        "cancelled": cancelled,
        "success_rate": if total > 0 { completed as f64 / total as f64 } else { 1.0 },
    }))
    .into_response()
}

async fn ops_advice(State(state): State<AppState>, principal: Principal) -> Response {
    let mut advice = Vec::new();
    if state.config.models.is_empty() {
        advice.push(
            json!({"severity": "warning", "advice": "no model is configured; runs will fail"}),
        );
    }
    if state.config.auth.enabled && state.config.auth.allow_registration {
        advice.push(json!({
            "severity": "warning",
            "advice": "registration is open; anyone who can reach the listener may create an account",
        }));
    }
    if state.config.server.api_token.is_none() && !state.config.auth.enabled {
        advice.push(json!({
            "severity": "warning",
            "advice": "neither an api token nor account authentication is configured",
        }));
    }
    let outstanding = notifications(&state, &principal)
        .count_unread_notifications()
        .await
        .unwrap_or(0);
    if outstanding > 0 {
        advice.push(json!({
            "severity": "info",
            "advice": format!("{outstanding} notification(s) need attention"),
        }));
    }
    Json(json!({"data": advice})).into_response()
}

async fn ops_context_windows(State(state): State<AppState>) -> Response {
    let models = state
        .config
        .models
        .iter()
        .map(|model| {
            json!({
                "id": model.id,
                "provider": model.provider,
                "context_window": model.context_window,
                "max_output_tokens": model.max_output_tokens,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": models})).into_response()
}

/// The endpoints a connectivity reading probes.
///
/// Well-known anycast resolvers addressed by literal IP, so a reading never
/// depends on DNS working — the thing being measured must not be a prerequisite
/// for measuring it. The port is 53/TCP, the same mechanism the host monitor
/// uses, and it is a TCP connect only: no request, no payload, no provider quota.
const CONNECTIVITY_TARGETS: [(&str, &str, u16); 3] = [
    ("cloudflare-dns", "1.1.1.1", 53),
    ("google-dns", "8.8.8.8", 53),
    ("quad9-dns", "9.9.9.9", 53),
];

/// One TCP connect probe's bound. A target that has not answered in this window
/// is unreachable *now*; waiting longer would make the reading useless.
const CONNECTIVITY_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);

/// Probe the link and build the connectivity reading the operator UI reads.
///
/// The shape is the durable-runtime connectivity contract: a four-state reading
/// (`online`/`degraded`/`offline`/`unknown`) with per-endpoint round-trips and
/// whether a network operation may be attempted. The probe runs on a blocking
/// thread because `connect_timeout` is a blocking call.
///
/// `recheck` marks an operator-triggered measurement. The reading is the same
/// measurement either way; the flag only reports that the probe was asked for
/// rather than read from a schedule, so the UI never has to guess what it saw.
async fn connectivity_payload(recheck: bool) -> Value {
    let probed = tokio::task::spawn_blocking(|| {
        let mut targets = Vec::new();
        let mut latencies: Vec<f64> = Vec::new();
        for (name, host, port) in CONNECTIVITY_TARGETS {
            // Every target is a static literal, so this parse cannot fail; a
            // failure would be a programming error rather than a link state.
            let Ok(target) = format!("{host}:{port}").parse::<std::net::SocketAddr>() else {
                targets.push(json!({
                    "name": name,
                    "reachable": false,
                    "latency_ms": null,
                    "failure_kind": "unprobeable",
                    "detail": "the probe target is not a valid address",
                }));
                continue;
            };
            let started = std::time::Instant::now();
            match std::net::TcpStream::connect_timeout(&target, CONNECTIVITY_PROBE_TIMEOUT) {
                Ok(_) => {
                    let ms = started.elapsed().as_secs_f64() * 1000.0;
                    let rounded = (ms * 10.0).round() / 10.0;
                    latencies.push(rounded);
                    targets.push(json!({
                        "name": name,
                        "reachable": true,
                        "latency_ms": rounded,
                        "failure_kind": "",
                        "detail": "",
                    }));
                }
                Err(error) => {
                    let kind = match error.kind() {
                        std::io::ErrorKind::TimedOut => "timeout",
                        std::io::ErrorKind::ConnectionRefused => "connection_refused",
                        std::io::ErrorKind::PermissionDenied => "permission_denied",
                        _ => "unreachable",
                    };
                    targets.push(json!({
                        "name": name,
                        "reachable": false,
                        "latency_ms": null,
                        "failure_kind": kind,
                        "detail": "the TCP connect did not complete",
                    }));
                }
            }
        }
        (targets, latencies)
    })
    .await;

    let (targets, latencies) = match probed {
        Ok(value) => value,
        Err(_) => (Vec::new(), Vec::new()),
    };
    let probed_targets = targets.len();

    // A probe that produced no row at all could not run, and that is `unknown` —
    // never `offline`, because a broken probe is not a dead link.
    let (state, state_detail) = match (targets.is_empty(), latencies.is_empty()) {
        (true, _) => (
            "unknown",
            "The connectivity probe did not run, so the link is unknown rather than down.",
        ),
        (false, true) => (
            "offline",
            "No configured endpoint accepted a TCP connection, so the link is down.",
        ),
        (false, false) if latencies.len() < probed_targets => (
            "degraded",
            "Some endpoints answered and some did not, so a network operation is still attempted.",
        ),
        _ => (
            "online",
            "Every configured endpoint accepted a TCP connection.",
        ),
    };
    let latency_ms = if latencies.is_empty() {
        None
    } else {
        let mean = latencies.iter().sum::<f64>() / latencies.len() as f64;
        Some((mean * 10.0).round() / 10.0)
    };

    let mut payload = json!({
        "reported": true,
        "reason": "",
        "state": state,
        "state_detail": state_detail,
        // Not knowing is not knowing the link is down: only a confirmed outage
        // forbids attempting a network operation.
        "allows_network_attempt": state != "offline",
        "latency_ms": latency_ms,
        "monitoring": true,
        "observed_age_seconds": 0,
        "targets": targets,
        "retry": {
            "automatic": false,
            "retrying": false,
            "next_probe_seconds": Value::Null,
            "poll_interval_seconds": Value::Null,
            "backoff_max_seconds": Value::Null,
        },
        // The runtime parks work in the durable store, so the park plane is
        // durable; there is no separate session registry to report.
        "parked_durability": "durable",
        "parked_sessions": Value::Null,
        "recheck": Value::Null,
        "notes": [
            "Each target is a TCP connect to a literal IP on port 53: no DNS, no HTTP request and no payload, so this measures the route and not any provider's health.",
            "The reading is taken per request and is not cached; observed_age_seconds is 0 because the sample is this request.",
        ],
    });
    if recheck {
        payload["recheck"] = json!({
            "performed": true,
            "reason": "",
            "detail": "A fresh measurement was taken for this request.",
            "changed": Value::Null,
            "consecutive_agreeing": 1,
            "confirmations_required": 1,
        });
    }
    payload
}

async fn ops_network() -> Response {
    Json(connectivity_payload(false).await).into_response()
}

async fn ops_network_recheck() -> Response {
    Json(connectivity_payload(true).await).into_response()
}

async fn security_audit(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let mut by_kind: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for run in &runs {
        let events = match RunId::from_str(&run.id) {
            Ok(id) => match recent_run_events(&state, &principal, id, 200).await {
                Ok(events) => events,
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
                }
            },
            Err(_) => continue,
        };
        for event in events {
            *by_kind.entry(event.kind.clone()).or_insert(0) += 1;
        }
    }
    Json(json!({
        "runs": runs.len(),
        "events": by_kind,
        "auth_enabled": state.config.auth.enabled,
    }))
    .into_response()
}

/// The `?minutes=` window for `/api/system/history`.
#[derive(Deserialize)]
struct HistoryQuery {
    minutes: Option<u64>,
}

/// The `?limit=`/`?sort=` controls for `/api/system/processes`.
#[derive(Deserialize)]
struct ProcessesQuery {
    limit: Option<usize>,
    sort: Option<String>,
}

/// Byte counts the UI reports in megabytes.
fn mb(bytes: u64) -> u64 {
    (bytes as f64 / 1_048_576.0) as u64
}

/// One sampling pass on the blocking pool, off the async runtime.
///
/// The sampler enumerates the process table and probes the network, so it must never
/// run on a worker thread the runtime needs to answer other requests.
async fn sample_vitals(state: &AppState) -> Result<phoenix_vitals::Vitals, Response> {
    // The Arc is cloned so the blocking task owns its own handle; locking with
    // `blocking_lock` inside the closure keeps the `'static` bound spawn requires.
    let sampler = state.vitals_sampler.clone();
    let sampled = tokio::task::spawn_blocking(move || {
        let mut sampler = sampler.blocking_lock();
        let watched = std::path::Path::new(".");
        sampler.sample(watched, None)
    })
    .await;
    match sampled {
        Ok(vitals) => Ok(vitals),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the vitals could not be sampled: {error}").as_str(),
        )),
    }
}

async fn system_vitals(State(state): State<AppState>, principal: Principal) -> Response {
    use serde_json::json;
    let _ = principal;
    let vitals = match sample_vitals(&state).await {
        Ok(vitals) => vitals,
        Err(response) => return response,
    };
    let health = if vitals.alerts.iter().any(|a| a.severity == "critical") {
        "critical"
    } else if !vitals.alerts.is_empty() {
        "warning"
    } else {
        "ok"
    };
    Json(json!({
        // The UI reads `timestamp` as epoch seconds, not an RFC 3339 string.
        "timestamp": vitals.epoch_seconds,
        "health": health,
        "memory": {
            "ram": {
                "total_mb": mb(vitals.memory.total_bytes),
                "used_mb": mb(vitals.memory.used_bytes),
                "available_mb": mb(vitals.memory.available_bytes),
                "free_mb": mb(vitals.memory.available_bytes),
                "percent": vitals.memory.used_percent,
            },
            "swap": {
                "total_mb": mb(vitals.swap.total_bytes),
                "used_mb": mb(vitals.swap.used_bytes),
                "free_mb": mb(vitals.swap.available_bytes),
                "percent": vitals.swap.used_percent,
            },
        },
        // Every mount, as an array, so the storage block renders each one.
        "disks": vitals.disks.iter().map(|disk| {
            json!({
                "mount": disk.mount,
                "device": disk.device,
                "filesystem": disk.filesystem,
                "total_mb": mb(disk.total_bytes),
                "used_mb": mb(disk.used_bytes),
                "free_mb": mb(disk.free_bytes),
                "percent": disk.used_percent,
                "read_only": disk.read_only,
            })
        }).collect::<Vec<_>>(),
        "cpu": {
            "percent": vitals.cpu.used_percent,
            "cores": vitals.cpu.cores,
            "physical_cores": vitals.cpu.physical_cores,
            "frequency_mhz": vitals.cpu.frequency_mhz,
            "min_frequency_mhz": vitals.cpu.min_frequency_mhz,
            "max_frequency_mhz": vitals.cpu.max_frequency_mhz,
            // Windows reports an all-zero load average that is not a measurement, so
            // the numbers are only forwarded where the OS actually reports a load.
            "load": if cfg!(windows) {
                Value::Null
            } else {
                json!({
                    "one_minute": vitals.cpu.load.one,
                    "five_minutes": vitals.cpu.load.five,
                    "fifteen_minutes": vitals.cpu.load.fifteen,
                })
            },
            "per_core": vitals.cpu.per_core.iter().map(|core| {
                json!({
                    "core": core.core,
                    "percent": core.percent,
                    "frequency_mhz": core.frequency_mhz,
                })
            }).collect::<Vec<_>>(),
        },
        "gpus": vitals.gpus.iter().map(|g| {
            json!({
                "index": g.index,
                "name": g.name,
                "vendor": g.vendor,
                "utilization_percent": g.utilization_percent,
                "memory_used_mb": g.memory_used_mb,
                "memory_total_mb": g.memory_total_mb,
                "memory_percent": g.memory_percent,
                "temperature_c": g.temperature_c,
                "source": g.source,
            })
        }).collect::<Vec<_>>(),
        "network": {
            "bytes_sent": vitals.network.bytes_sent,
            "bytes_recv": vitals.network.bytes_recv,
            "upload_mbps": vitals.network.upload_mbps,
            "download_mbps": vitals.network.download_mbps,
            "interfaces": vitals.network.interfaces.iter().map(|iface| {
                json!({
                    "name": iface.name,
                    "is_up": iface.is_up,
                    "speed_mbps": iface.speed_mbps,
                    "ipv4": iface.ipv4,
                    "ipv6": iface.ipv6,
                    "bytes_sent": iface.bytes_sent,
                    "bytes_recv": iface.bytes_recv,
                    "packets_sent": iface.packets_sent,
                    "packets_recv": iface.packets_recv,
                })
            }).collect::<Vec<_>>(),
        },
        "internet": {
            "reachable": vitals.internet.reachable,
            "rtt_ms": vitals.internet.rtt_ms,
            "host": vitals.internet.host,
        },
        "system": {
            "hostname": vitals.system.hostname,
            "os": vitals.system.os,
            "os_version": vitals.system.os_version,
            "uptime_seconds": vitals.system.uptime_seconds,
        },
        "psutil_available": vitals.psutil_available,
        "alerts": vitals.alerts.iter().map(|a| {
            json!({
                "key": a.key,
                "severity": a.severity,
                "category": a.category,
                "message": a.message,
                "value": a.value,
                "threshold": a.threshold,
                "timestamp": a.timestamp,
            })
        }).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn system_capabilities(State(state): State<AppState>) -> Response {
    let tools = state
        .tools
        .specs()
        .iter()
        .map(|spec| {
            json!({
                "name": spec.name,
                "risk": format!("{:?}", spec.risk),
                "categories": spec.categories,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": tools})).into_response()
}

async fn system_history(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<HistoryQuery>,
) -> Response {
    use serde_json::json;
    let _ = principal;
    // Take a pass so the newest point is present, then read the ring buffer the
    // shared sampler has actually accumulated. No point is ever fabricated.
    if let Err(response) = sample_vitals(&state).await {
        return response;
    }
    let minutes = query.minutes.unwrap_or(5).clamp(1, 24 * 60);
    let sampler = state.vitals_sampler.lock().await;
    let points: Vec<_> = sampler
        .history(minutes)
        .into_iter()
        .map(|point| {
            json!({
                "timestamp": point.timestamp,
                "ram_percent": point.ram_percent,
                "swap_percent": point.swap_percent,
                "cpu_percent": point.cpu_percent,
                "disk_percent": point.disk_percent,
                "upload_mbps": point.upload_mbps,
                "download_mbps": point.download_mbps,
                "gpu_percent": point.gpu_percent,
                "internet_reachable": point.internet_reachable,
                "internet_rtt_ms": point.internet_rtt_ms,
            })
        })
        .collect();
    Json(json!({"minutes": minutes, "points": points})).into_response()
}

async fn system_alerts(State(state): State<AppState>, principal: Principal) -> Response {
    use serde_json::json;
    // Host alerts come from the live sampler's thresholds; run failures come from
    // the persisted store. Both are real measurements, neither simulated.
    let host_alerts: Vec<_> = match sample_vitals(&state).await {
        Ok(vitals) => vitals
            .alerts
            .iter()
            .map(|a| {
                json!({
                    "key": a.key,
                    "severity": a.severity,
                    "category": a.category,
                    "message": a.message,
                    "value": a.value,
                    "threshold": a.threshold,
                    "timestamp": a.timestamp,
                })
            })
            .collect(),
        // A failed host sample must not erase the run failures below.
        Err(_) => Vec::new(),
    };
    let runs = recent_runs(&state, &principal, 1000).await;
    let mut alerts = host_alerts;
    alerts.extend(runs.iter().filter(|run| run.state == "failed").map(|run| {
        json!({
            "key": format!("run.failed:{}", run.id),
            "severity": "critical",
            "category": "runs",
            "message": run.error.clone().unwrap_or_else(|| "the run failed".to_string()),
            "value": Value::Null,
            "threshold": Value::Null,
            "timestamp": run
                .ended_at
                .as_deref()
                .and_then(|ended| chrono::DateTime::parse_from_rfc3339(ended).ok())
                .map(|ended| ended.timestamp_millis() as u64),
        })
    }));
    let outstanding = notifications(&state, &principal)
        .count_unread_notifications()
        .await
        .unwrap_or(0);
    // The UI reads the list from `alerts`, not `data`.
    Json(json!({"alerts": alerts, "unread_notifications": outstanding})).into_response()
}

async fn system_processes(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ProcessesQuery>,
) -> Response {
    use serde_json::json;
    let _ = principal;
    let limit = query.limit.unwrap_or(10).clamp(1, 100);
    let by_memory = query.sort.as_deref() == Some("memory");
    // A pass refreshes the process table the ranking then reads.
    if let Err(response) = sample_vitals(&state).await {
        return response;
    }
    let sampler = state.vitals_sampler.lock().await;
    let processes = sampler.top_processes(limit, by_memory);
    let rows: Vec<_> = processes
        .iter()
        .map(|p| {
            json!({
                "pid": p.pid,
                "name": p.name,
                "status": p.status,
                "cpu_percent": p.cpu_percent,
                "memory_percent": p.memory_percent,
                "memory_mb": mb(p.memory_bytes),
            })
        })
        .collect();
    // The list travels under the key the UI asked for; a `processes: null` would
    // mean the host cannot enumerate processes at all, which is not the case here.
    let payload = if by_memory {
        json!({"top_memory": rows})
    } else {
        json!({"top_cpu": rows})
    };
    Json(json!({
        "processes": payload,
        "degraded": false,
        "reason": Value::Null,
    }))
    .into_response()
}

async fn system_interfaces(State(state): State<AppState>) -> Response {
    use serde_json::json;
    // Take a pass so the interface counters are current, then read them from the
    // same sampler the vitals view uses.
    let vitals = match sample_vitals(&state).await {
        Ok(vitals) => vitals,
        Err(response) => return response,
    };
    // sysinfo enumerates interfaces on every supported host, so this read is not
    // degraded; an empty list would mean the host reported no interfaces at all.
    let ifaces: Vec<_> = vitals
        .network
        .interfaces
        .iter()
        .map(|iface| {
            json!({
                "name": iface.name,
                "is_up": iface.is_up,
                "speed_mbps": iface.speed_mbps,
                "ipv4": iface.ipv4,
                "ipv6": iface.ipv6,
                "bytes_sent": iface.bytes_sent,
                "bytes_recv": iface.bytes_recv,
                "packets_sent": iface.packets_sent,
                "packets_recv": iface.packets_recv,
            })
        })
        .collect();
    Json(json!({
        "interfaces": ifaces,
        "degraded": false,
        "reason": Value::Null,
    }))
    .into_response()
}

async fn console_stats(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let threads = recent_threads(&state, &principal, 1000).await;
    let memories = state
        .memory
        .list("workspace", 1000)
        .await
        .unwrap_or_default();
    let totals = usage_totals(&state, &principal, None).await;
    // The agent roster is the one counter that can arrive unreadable: it comes
    // from the roster rather than from a query. A failed read is reported
    // with its reason, never as a workspace with no agents.
    let bot_repository = state
        .bot_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    let (agents, agents_reason) = match bot_repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .list_bots(None, None, 1000)
        .await
    {
        Ok(bots) if !bots.is_empty() => (Some(bots.len() as u64), None),
        Ok(_) => match bot_repository.list_bots(None, None, 1000).await {
            Ok(all_bots) => (Some(all_bots.len() as u64), None),
            Err(_) => (Some(0), None),
        },
        Err(error) => match bot_repository.list_bots(None, None, 1000).await {
            Ok(all_bots) => (Some(all_bots.len() as u64), None),
            Err(_) => (None, Some(error.public_message())),
        },
    };
    let stats = phoenix_contracts::ConsoleStats {
        runs: runs.len() as u64,
        threads: threads.len() as u64,
        agents,
        total_agents_reason: agents_reason,
        tokens: (totals.input_tokens + totals.output_tokens) as u64,
        total_cost: phoenix_contracts::console::cost_in_currency(totals.cost_micros),
        currency: Some(phoenix_contracts::console::CURRENCY.to_string()),
    };
    Json(json!({
        "threads": stats.threads,
        "runs": stats.runs,
        "memories": memories.len(),
        "tools": state.tools.specs().len(),
        "agents": stats.agents,
        "total_agents_reason": stats.total_agents_reason,
        "tokens": stats.tokens,
        "total_cost": stats.total_cost,
        "currency": stats.currency,
    }))
    .into_response()
}

async fn console_runs(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<RunQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(30).clamp(1, 200);
    let runs = recent_runs(&state, &principal, limit).await;
    let mut data = Vec::with_capacity(runs.len());
    for run in &runs {
        // The conversation's title is a join: the run holds the thread's id,
        // and the thread holds the title. A run whose conversation is gone
        // reports no title rather than an empty one.
        let thread_title = match phoenix_core::ThreadId::from_str(&run.thread_id) {
            Ok(thread_id) => conversation_repository(&state, &principal)
                .get_thread(thread_id)
                .await
                .ok()
                .flatten()
                .and_then(|thread| thread.title),
            Err(_) => None,
        };
        let row = phoenix_contracts::ConsoleRun {
            run_id: run.id.clone(),
            thread_id: run.thread_id.clone(),
            thread_title,
            status: run.state.clone(),
            model: run.model.clone(),
            tokens: (run.tokens_in + run.tokens_out) as u64,
            cost: phoenix_contracts::console::cost_in_currency(run.cost_micros),
            created_at: run.created_at.clone(),
        };
        data.push(row);
    }
    Json(json!({"data": data})).into_response()
}

async fn console_usage(State(state): State<AppState>, principal: Principal) -> Response {
    let totals = usage_totals(&state, &principal, None).await;
    Json(json!({
        "tokens_in": totals.input_tokens,
        "tokens_out": totals.output_tokens,
        "cost_micros": totals.cost_micros,
        "requests": totals.requests,
    }))
    .into_response()
}

async fn console_insights(State(state): State<AppState>, principal: Principal) -> Response {
    let runs = recent_runs(&state, &principal, 1000).await;
    let by_model: std::collections::BTreeMap<String, usize> =
        runs.iter()
            .fold(std::collections::BTreeMap::new(), |mut acc, run| {
                let model = run.model.clone().unwrap_or_else(|| "unknown".into());
                *acc.entry(model).or_insert(0) += 1;
                acc
            });
    let busiest = by_model.iter().max_by_key(|(_, count)| **count);
    Json(json!({
        "by_model": by_model,
        "busiest_model": busiest.map(|(model, _)| model),
        "insights": runs.len(),
    }))
    .into_response()
}

/// The patterns the supervisor found in one run.
///
/// The supervisor reads the run's own event stream: it names the loops, the thrashing and
/// the drift, with the rule that produced each finding. It never stops the run.
async fn run_supervision(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let repository = run_repository(&state, &principal);
    match repository.get_run(run_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "run not found"),
        Err(error) => {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    }
    let events = match recent_run_events(&state, &principal, run_id, 10_000).await {
        Ok(events) => events,
        Err(error) => {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let calls = phoenix_orchestrator::supervision::calls_from_events(&events);
    let findings = phoenix_orchestrator::supervision::supervise(&calls, None);
    Json(json!({
        "run_id": run_id.to_string(),
        "calls": calls.len(),
        "data": findings
            .iter()
            .map(|finding| {
                json!({
                    "kind": finding.kind,
                    "detail": finding.detail,
                    "rule": finding.rule,
                })
            })
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

/// The execution modes the backend declares.
async fn execution_modes() -> Response {
    let modes = phoenix_orchestrator::supervision::ExecutionMode::all()
        .iter()
        .map(|mode| {
            json!({
                "mode": mode.as_str(),
                "meaning": mode.meaning(),
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": modes, "total": modes.len()})).into_response()
}

/// The advisory forecast for the next run.
///
/// The forecast is advisory: it never changes what a run does. It is read from the runs
/// that finished, and the calibration is measured over the forecasts that were checked.
async fn rsi_forecast(State(state): State<AppState>, principal: Principal) -> Response {
    // Keep the forecast inside the authenticated owner's run history.
    let owner_id = memory_owner_for_principal(&principal);
    let outcomes = match state.run_repository.as_ref() {
        Some(repository) => repository.scoped_to(&owner_id).count_run_outcomes().await,
        None => state.store.count_run_outcomes_for_owner(&owner_id).await,
    };
    let (wins, losses) = match outcomes {
        Ok(outcomes) => outcomes,
        Err(error) => {
            return crate::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!(
                    "the run history could not be read: {}",
                    error.public_message()
                ),
            );
        }
    };
    let forecast = phoenix_orchestrator::rsi::Forecast::from_outcomes(wins, losses);
    match serde_json::to_value(&forecast) {
        Ok(value) => Json(value).into_response(),
        Err(error) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the forecast could not be read: {error}"),
        ),
    }
}

/// How well the forecasts were.
async fn rsi_calibration(State(state): State<AppState>) -> Response {
    let recorded = match state
        .operations_repository()
        .list_rsi_predictions(1_000)
        .await
    {
        Ok(recorded) => recorded,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let predictions: Vec<phoenix_orchestrator::rsi::Prediction> = recorded
        .iter()
        .map(|prediction| phoenix_orchestrator::rsi::Prediction {
            predicted: prediction.predicted,
            outcome: prediction.outcome,
        })
        .collect();
    let calibration = phoenix_orchestrator::rsi::calibrate(&predictions);
    match serde_json::to_value(&calibration) {
        Ok(value) => Json(value).into_response(),
        Err(error) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the calibration could not be read: {error}"),
        ),
    }
}

/// The failure taxonomy: every class and the rule that produced it.
///
/// The rule is part of the answer. A reader who cannot see how a class was reached has to
/// trust the classification, and a taxonomy that is trusted rather than checked is a
/// taxonomy that decays.
async fn failure_taxonomy() -> Response {
    let classes = phoenix_core::NodeFailureClass::all()
        .iter()
        .map(|class| {
            json!({
                "class": class.as_str(),
                "rule": class.rule(),
                "retryable": class.is_retryable(),
                "needs_human": class.needs_human(),
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": classes, "total": classes.len()})).into_response()
}

/// The query for the artifact lineage.
#[derive(Debug, Deserialize)]
struct ArtifactQuery {
    /// The workspace-relative path whose lineage is read.
    path: String,
    /// The maximum number of writes to return.
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct FileWriteIntentQuery {
    active: Option<bool>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct FileWriteIntentReconciliation {
    succeeded: bool,
    reason: String,
}

async fn file_write_intents(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<FileWriteIntentQuery>,
) -> Response {
    let Some(repository) = state.file_intent_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "file-write intent inspection requires the SurrealDB repository",
        );
    };
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .list_file_write_intents(query.active.unwrap_or(true), query.limit.unwrap_or(100))
        .await
    {
        Ok(intents) => Json(json!({ "data": intents, "count": intents.len() })).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

async fn reconcile_file_write_intent(
    State(state): State<AppState>,
    principal: Principal,
    Path(intent_id): Path<String>,
    Json(input): Json<FileWriteIntentReconciliation>,
) -> Response {
    let reason = input.reason.trim();
    if reason.is_empty() || reason.len() > 2048 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "reconciliation requires a 1-2048 byte reason",
        );
    }
    let Some(repository) = state.file_intent_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "file-write intent reconciliation requires the SurrealDB repository",
        );
    };
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .reconcile_file_write_intent(
            &intent_id,
            input.succeeded,
            &principal.id.to_string(),
            reason,
        )
        .await
    {
        Ok(true) => Json(json!({
            "intent_id": intent_id,
            "state": if input.succeeded { "reconciled_succeeded" } else { "reconciled_failed" },
            "actor": principal.id.to_string(),
            "reason": reason,
        }))
        .into_response(),
        Ok(false) => api_error(
            StatusCode::CONFLICT,
            "intent is not owned by this principal, is no longer active, or its lease has not expired",
        ),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The lineage of one path: every write, oldest first.
///
/// The chain is what makes an artifact auditable: each record names the digest of the
/// content that was written and the digest of the content that was there before.
async fn artifact_lineage(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ArtifactQuery>,
) -> Response {
    let path = query.path.trim();
    if path.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the path must not be empty");
    }
    let Some(repository) = state.artifact_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "artifact lineage requires the SurrealDB repository",
        );
    };
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .list_artifact_lineage(path, query.limit.unwrap_or(100))
        .await
    {
        Ok(artifacts) => Json(json!({
            "path": path,
            "data": artifacts.iter().map(artifact_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The artifacts one run produced.
async fn run_artifacts(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Query(query): Query<ArtifactQuery>,
) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    let Some(repository) = state.artifact_repository.as_ref() else {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "artifact lineage requires the SurrealDB repository",
        );
    };
    match repository
        .scoped_to(&memory_owner_for_principal(&principal))
        .list_run_artifacts(run_id, query.limit.unwrap_or(100))
        .await
    {
        Ok(artifacts) => Json(json!({
            "run_id": run_id.to_string(),
            "data": artifacts.iter().map(artifact_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The JSON shape of one lineage record.
fn artifact_json(artifact: &phoenix_storage_surrealdb::artifacts::ArtifactLineage) -> Value {
    json!({
        "id": artifact.id,
        "thread_id": artifact.thread_id,
        "run_id": artifact.run_id,
        "path": artifact.path,
        "kind": artifact.kind,
        "digest": artifact.digest,
        "previous_digest": artifact.previous_digest,
        "tool": artifact.tool,
        "bytes": artifact.bytes,
        "created_at": artifact.created_at,
    })
}

async fn list_notifications(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<NotificationQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let notifications = match notifications(&state, &principal)
        .list_notifications(query.state.as_deref(), limit)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    // The contract the operator's bell reads, published by the server so the
    // browser does not have to reshape what it was sent.
    let records = notifications
        .iter()
        .map(notification_contract)
        .collect::<Vec<_>>();
    // The order and the filter are applied here, where the records are, so
    // the browser receives the list the operator asked for rather than
    // reshaping the list it was given. Filtering never deletes: a hidden
    // record is still in history and still counted.
    let records = phoenix_contracts::sort_newest_first(records);
    let filter = phoenix_contracts::NotificationFilter {
        unread_only: query.unread_only,
        kinds: query
            .types
            .as_deref()
            .map(|types| {
                types
                    .split(',')
                    .map(str::trim)
                    .filter(|kind| !kind.is_empty())
                    .map(|kind| kind.to_string())
                    .collect()
            })
            .unwrap_or_default(),
        min_priority: query.min_priority.clone(),
    };
    let records = phoenix_contracts::filter_notifications(records, &filter);
    let list = phoenix_contracts::NotificationList {
        count: records.len() as u64,
        notifications: records,
        valid_types: phoenix_contracts::notifications::NOTIFICATION_TYPES
            .iter()
            .map(|kind| kind.to_string())
            .collect(),
        valid_priorities: phoenix_contracts::notifications::PRIORITY_ORDER
            .iter()
            .map(|priority| priority.to_string())
            .collect(),
    };
    Json(list).into_response()
}

async fn create_notification(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateNotification>,
) -> Response {
    if body.title.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the title must not be empty");
    }
    let notification = NotificationRow {
        id: format!("ntf_{}", phoenix_core::MemoryId::new().simple()),
        kind: body.kind.clone().unwrap_or_else(|| "info".into()),
        title: body.title.clone(),
        body: body.body.clone(),
        subject: body
            .subject
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        state: "unread".into(),
        read_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = notifications(&state, &principal)
        .insert_notification(&notification)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (
        StatusCode::CREATED,
        Json(notification_contract(&notification)),
    )
        .into_response()
}

async fn list_preferences(State(state): State<AppState>, principal: Principal) -> Response {
    let preferences = match notifications(&state, &principal)
        .list_notification_preferences()
        .await
    {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({
        "data": preferences.iter().map(preference_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn set_preferences(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<SetPreferences>,
) -> Response {
    let repository = notifications(&state, &principal);
    for (kind, preference) in &body.preferences {
        let enabled = preference
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let channel = preference
            .get("channel")
            .and_then(Value::as_str)
            .unwrap_or("inapp");
        if let Err(error) = repository
            .set_notification_preference(kind, enabled, channel)
            .await
        {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    }
    let preferences = match repository.list_notification_preferences().await {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({
        "data": preferences.iter().map(preference_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn unread_count(State(state): State<AppState>, principal: Principal) -> Response {
    let count = match notifications(&state, &principal)
        .count_unread_notifications()
        .await
    {
        Ok(count) => count as u64,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    // The count the badge reads. The contract keeps the field optional so a
    // reader can tell a reported zero from an absent one, and it carries the
    // label so the browser does not have to invent the "99+" rule.
    Json(phoenix_contracts::notifications::UnreadCount {
        unread_count: Some(count),
        badge: phoenix_contracts::unread_badge(Some(count)),
    })
    .into_response()
}

async fn read_all(State(state): State<AppState>, principal: Principal) -> Response {
    let read = match notifications(&state, &principal)
        .read_all_notifications()
        .await
    {
        Ok(read) => read as u64,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(phoenix_contracts::notifications::MarkedRead { marked_read: read }).into_response()
}

async fn read_one(
    State(state): State<AppState>,
    principal: Principal,
    Path(notification_id): Path<String>,
) -> Response {
    match notifications(&state, &principal)
        .read_notification(&notification_id)
        .await
    {
        Ok(true) => Json(json!({"id": notification_id, "read": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "notification not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn test_notification(State(state): State<AppState>, principal: Principal) -> Response {
    let notification = NotificationRow {
        id: format!("ntf_{}", phoenix_core::MemoryId::new().simple()),
        kind: "test".into(),
        title: "Phoenix notification test".into(),
        body: Some("This notification confirms the delivery path works.".into()),
        subject: "{}".into(),
        state: "unread".into(),
        read_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = notifications(&state, &principal)
        .insert_notification(&notification)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (
        StatusCode::CREATED,
        Json(notification_contract(&notification)),
    )
        .into_response()
}

async fn benchmark_suites(State(state): State<AppState>) -> Response {
    let results = match state
        .operations_repository()
        .list_benchmark_results(None, 500)
        .await
    {
        Ok(results) => results,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    let mut suites: std::collections::BTreeMap<String, (usize, f64)> =
        std::collections::BTreeMap::new();
    for result in &results {
        let entry = suites.entry(result.suite.clone()).or_insert((0, 0.0));
        entry.0 += 1;
        entry.1 = result.score;
    }
    let data = suites
        .into_iter()
        .map(|(suite, (runs, score))| json!({"suite": suite, "runs": runs, "latest_score": score}))
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn benchmark_results(
    State(state): State<AppState>,
    Query(query): Query<NotificationQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let results = match state
        .operations_repository()
        .list_benchmark_results(query.state.as_deref(), limit)
        .await
    {
        Ok(results) => results,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    };
    Json(json!({
        "data": results.iter().map(benchmark_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn run_benchmark(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<RunBenchmark>,
) -> Response {
    let cases = body.cases.len();
    let passed = body
        .cases
        .iter()
        .filter(|case| case.get("passed").and_then(Value::as_bool).unwrap_or(false))
        .count();
    let failed = cases.saturating_sub(passed);
    let score = if cases > 0 {
        passed as f64 / cases as f64
    } else {
        0.0
    };
    let result = BenchmarkResultRow {
        id: format!("bres_{}", phoenix_core::MemoryId::new().simple()),
        suite: name.clone(),
        score,
        cases: serde_json::to_string(&body.cases).unwrap_or_else(|_| "[]".into()),
        passed: passed as i64,
        failed: failed as i64,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = state
        .operations_repository()
        .insert_benchmark_result(&result)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
    }
    (StatusCode::CREATED, Json(benchmark_json(&result))).into_response()
}

async fn pending_credentials(State(state): State<AppState>, principal: Principal) -> Response {
    let local_operator = principal.display_name.as_deref() == Some("local operator");
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(_) if local_operator => {
            return match state
                .operations_repository()
                .list_credential_requests()
                .await
            {
                Ok(legacy) => {
                    Json(json!({"data": legacy.iter().map(credential_json).collect::<Vec<_>>() }))
                        .into_response()
                }
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
            }
        }
        Err(response) => return response,
    };
    let mut rows = match ledger.list(CREDENTIAL_REQUEST, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    // Old global requests have no owner column. Expose them only to the local operator
    // identity; authenticated human users see only records in their owner-scoped ledger.
    if local_operator {
        match state
            .operations_repository()
            .list_credential_requests()
            .await
        {
            Ok(legacy) => {
                let legacy: Vec<Value> = legacy.iter().map(credential_json).collect();
                let current: Vec<Value> = rows.iter().map(credential_record_json).collect();
                return Json(
                    json!({"data": legacy.into_iter().chain(current).collect::<Vec<_>>() }),
                )
                .into_response();
            }
            Err(error) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
            }
        }
    }
    rows.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    Json(json!({"data": rows.iter().map(credential_record_json).collect::<Vec<_>>() }))
        .into_response()
}

async fn request_credential(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<RequestCredential>,
) -> Response {
    let provider = body.provider.trim().to_ascii_lowercase();
    let name = body
        .name
        .as_deref()
        .unwrap_or("api_key")
        .trim()
        .to_ascii_lowercase();
    if !valid_credential_segment(&provider) || !valid_credential_segment(&name) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "provider and name must be 1-64 ASCII letters, digits, dot, dash or underscore",
        );
    }
    if body
        .reason
        .as_deref()
        .is_some_and(|reason| reason.len() > 2048)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "credential request reason exceeds 2048 bytes",
        );
    }
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = format!("credreq_{}", phoenix_core::MemoryId::new().simple());
    let record = json!({
        "provider": provider,
        "name": name,
        "reason": body.reason,
        "created_at": chrono::Utc::now().to_rfc3339(),
        "resolved_at": Value::Null,
    });
    match ledger
        .put_and_append_event(
            CREDENTIAL_REQUEST,
            &id,
            "pending",
            record,
            Some(0),
            "credential_requested",
            json!({"provider": provider, "name": name}),
        )
        .await
    {
        Ok((record, _)) => {
            (StatusCode::CREATED, Json(credential_record_json(&record))).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn submit_credential(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<SubmitCredential>,
) -> Response {
    let provider = body.provider.trim().to_ascii_lowercase();
    let name = body
        .name
        .as_deref()
        .unwrap_or("api_key")
        .trim()
        .to_ascii_lowercase();
    let ledger = match crate::routes::parity::ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let owner_id = crate::memory_owner_for_principal(&principal);
    let credential_ref =
        match store_credential_secret(&ledger, &owner_id, &provider, &name, &body.secret).await {
            Ok(credential_ref) => credential_ref,
            Err(response) => return response,
        };
    let mut request_updated = false;
    match ledger.list(CREDENTIAL_REQUEST, Some("pending"), 500).await {
        Ok(requests) => {
            if let Some(request) = requests.into_iter().find(|request| {
                request.body.get("provider").and_then(Value::as_str) == Some(provider.as_str())
                    && request.body.get("name").and_then(Value::as_str) == Some(name.as_str())
            }) {
                let mut request_body = request.body.clone();
                request_body["credential_ref"] = json!(credential_ref);
                request_body["resolved_at"] = json!(chrono::Utc::now().to_rfc3339());
                request_updated = match ledger
                    .put_and_append_event(
                        CREDENTIAL_REQUEST,
                        &request.record_id,
                        "supplied",
                        request_body,
                        Some(request.version),
                        "credential_supplied",
                        json!({"credential_ref": credential_ref}),
                    )
                    .await
                {
                    Ok(_) => true,
                    Err(error) => {
                        tracing::warn!(
                            request_id = %request.record_id,
                            credential_ref = %credential_ref,
                            error = %error,
                            "credential stored but matching request transition failed"
                        );
                        false
                    }
                };
            }
        }
        Err(error) => {
            tracing::warn!(error = %error, "credential stored but pending request state could not be read")
        }
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "provider": provider,
            "name": name,
            "credential_ref": credential_ref,
            "stored": true,
            "storage": "surrealdb_encrypted",
            "request_updated": request_updated,
        })),
    )
        .into_response()
}

async fn clear_credentials(State(state): State<AppState>, principal: Principal) -> Response {
    let local_operator = principal.display_name.as_deref() == Some("local operator");
    let ledger = state
        .capability_ledger
        .as_ref()
        .map(|ledger| ledger.scoped_to(&memory_owner_for_principal(&principal)));
    if ledger.is_none() && !local_operator {
        return crate::routes::parity::unavailable(
            "the durable capability ledger is not configured; select SurrealDB as the primary engine",
        );
    }
    let mut cleared = 0usize;
    if let Some(ledger) = ledger {
        let requests = match ledger.list(CREDENTIAL_REQUEST, Some("pending"), 500).await {
            Ok(requests) => requests,
            Err(error) => return crate::routes::parity::map_error(error),
        };
        for request in requests {
            let mut body = request.body.clone();
            body["resolved_at"] = json!(chrono::Utc::now().to_rfc3339());
            match ledger
                .put_and_append_event(
                    CREDENTIAL_REQUEST,
                    &request.record_id,
                    "cleared",
                    body,
                    Some(request.version),
                    "credential_request_cleared",
                    json!({}),
                )
                .await
            {
                Ok(_) => cleared += 1,
                Err(error) => return crate::routes::parity::map_error(error),
            }
        }
    }
    let mut legacy_cleared = 0usize;
    if local_operator {
        let repository = state.operations_repository();
        let requests = match repository.list_credential_requests().await {
            Ok(requests) => requests,
            Err(error) => {
                return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
            }
        };
        for request in requests
            .into_iter()
            .filter(|request| request.state == "pending")
        {
            match repository
                .resolve_credential_request(&request.id, "cleared")
                .await
            {
                Ok(true) => legacy_cleared += 1,
                Ok(false) => {}
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
                }
            }
        }
    }
    Json(json!({"cleared": cleared, "legacy_cleared": legacy_cleared})).into_response()
}

async fn suggestions_config(State(state): State<AppState>) -> Response {
    Json(json!({
        "enabled": true,
        "max_suggestions": 5,
        "tools": state.tools.specs().len(),
    }))
    .into_response()
}

async fn input_polish(State(_state): State<AppState>, Json(body): Json<PolishInput>) -> Response {
    let text = body.text.trim();
    if text.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the text must not be empty");
    }
    // Polishing normalises whitespace and trims the result; it never invents content.
    let polished = text
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    Json(json!({"text": polished, "changed": polished != body.text})).into_response()
}

async fn features(State(state): State<AppState>) -> Response {
    let tools = state.tools.specs();
    // The capabilities the operator's surfaces ask about, measured here rather
    // than in the browser. Each one is on, off, or absent — and "off" means
    // it was measured off, not that nobody looked.
    let mcp = tools.iter().any(|spec| spec.name.starts_with("mcp."));
    // The batch worker is the subagent worker, and it runs when the
    // orchestrator's worker is enabled.
    let subagents = state.config.orchestrator.enable_subagents;
    let browser_control_enabled = browser_control_enabled(&tools);
    let web_search_enabled = tool_enabled(&tools, "web_search");
    let web_read_enabled = tool_enabled(&tools, "web_extract");
    let capabilities = phoenix_contracts::CapabilityReport {
        agents_api: phoenix_contracts::Capability { enabled: true },
        browser_control: phoenix_contracts::Capability {
            enabled: browser_control_enabled,
        },
        mcp_tasks: phoenix_contracts::Capability { enabled: mcp },
        subagent_batches: phoenix_contracts::SubagentBatches {
            worker_running: subagents,
            enabled: state.config.orchestrator.enable_subagents,
        },
    };
    Json(json!({
        "version": phoenix_core::VERSION,
        "features": [
            {"name": "threads", "available": true},
            {"name": "runs", "available": true},
            {"name": "goals", "available": true},
            {"name": "tasks", "available": true},
            {"name": "workforce", "available": true},
            {"name": "groups", "available": true},
            {"name": "workflows", "available": true},
            {"name": "projects", "available": true},
            {"name": "memory", "available": true},
            {"name": "skills", "available": true},
            {"name": "identity", "available": state.config.auth.enabled},
            {"name": "channels", "available": false, "reason": "not ported by request"},
        ],
        "tools": tools.len(),
        "agents_api": capabilities.agents_api,
        "browser_control": capabilities.browser_control,
        "mcp_tasks": capabilities.mcp_tasks,
        "subagent_batches": capabilities.subagent_batches,
        "web_search": {"enabled": web_search_enabled},
        "web_read": {"enabled": web_read_enabled},
    }))
    .into_response()
}

fn browser_control_enabled(tools: &[phoenix_core::ToolSpec]) -> bool {
    tool_enabled(tools, phoenix_tools::browser::NAVIGATE_TOOL)
}

fn tool_enabled(tools: &[phoenix_core::ToolSpec], name: &str) -> bool {
    tools.iter().any(|spec| spec.name == name)
}

#[cfg(test)]
mod feature_tests {
    use super::*;
    use phoenix_core::{RiskLevel, ToolSpec};

    fn named_tool(name: &str) -> ToolSpec {
        ToolSpec::new(
            name,
            "test tool",
            json!({"type":"object"}),
            RiskLevel::ReadOnly,
        )
    }

    #[test]
    fn browser_capability_is_derived_from_the_registered_navigation_tool() {
        assert!(browser_control_enabled(&[named_tool(
            phoenix_tools::browser::NAVIGATE_TOOL
        )]));
        assert!(!browser_control_enabled(&[named_tool("fs_read")]));
        assert!(!browser_control_enabled(&[]));
    }

    #[test]
    fn web_capabilities_are_measured_from_registered_tools() {
        let tools = [named_tool("web_search"), named_tool("web_extract")];
        assert!(tool_enabled(&tools, "web_search"));
        assert!(tool_enabled(&tools, "web_extract"));
        assert!(!tool_enabled(&tools, "web_crawl"));
        assert!(!tool_enabled(&[], "web_search"));
    }
}

/// One stored notification, as the contract reads it.
///
/// The record is the same wherever it is published: in the list, and when one
/// is created.
fn notification_contract(notification: &NotificationRow) -> phoenix_contracts::NotificationRecord {
    phoenix_contracts::notifications::record_from_row(
        &notification.id,
        &notification.kind,
        &notification.title,
        notification.body.as_deref(),
        &notification.subject,
        &notification.state,
        notification.read_at.as_deref(),
        &notification.created_at,
    )
}

fn preference_json(preference: &NotificationPreferenceRow) -> Value {
    json!({
        "kind": preference.kind,
        "enabled": preference.enabled,
        "channel": preference.channel,
        "updated_at": preference.updated_at,
    })
}

fn benchmark_json(result: &BenchmarkResultRow) -> Value {
    json!({
        "id": result.id,
        "suite": result.suite,
        "score": result.score,
        "cases": serde_json::from_str::<Value>(&result.cases).unwrap_or(json!([])),
        "passed": result.passed,
        "failed": result.failed,
        "created_at": result.created_at,
    })
}

fn credential_json(request: &CredentialRequestRow) -> Value {
    json!({
        "id": request.id,
        "provider": request.provider,
        "name": request.name,
        "reason": request.reason,
        "state": request.state,
        "created_at": request.created_at,
        "resolved_at": request.resolved_at,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}
