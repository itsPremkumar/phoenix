//! Orchestrator-level startup/shutdown reconciliation.
//!
//! These entry points are what the swarm supervisor calls when a swarm process starts and
//! stops. They wrap the per-service reconciliation so the supervisor does not need to know
//! about leases, fences, or telemetry directly.

use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::Result;
use crate::lease::{LeaseService, ReconcileReport};
use crate::storage::SwarmStore;
use crate::telemetry::{SwarmMetrics, Telemetry};

/// Reconcile a swarm's state on process startup.
///
/// * Reclaims any lease still held by a worker whose session is `Disconnected`/`Revoked`
///   (or missing) — those workers can no longer make progress.
/// * Emits a `RecoveryAction` event summarising the pass.
/// * Returns a metrics snapshot so the supervisor can log health immediately.
pub async fn reconcile_on_startup(
    store: &Arc<dyn SwarmStore>,
    config: &Arc<SwarmConfig>,
    now: &str,
) -> Result<(ReconcileReport, SwarmMetrics)> {
    let leases = LeaseService::new(Arc::clone(store), Arc::clone(config));
    let telemetry = Telemetry::new(Arc::clone(store), Arc::clone(config));

    let report = leases.reconcile_on_startup(now).await?;
    let metrics = telemetry.snapshot("*", now).await?;

    store
        .append_event(&crate::types::SwarmEvent::new(
            format!("recovery:startup:{}", now),
            None,
            None,
            None,
            crate::types::SwarmEventKind::RecoveryAction,
            serde_json::json!({
                "phase": "startup",
                "evaluated": report.evaluated,
                "reclaimed": report.reclaimed,
                "orphans": report.orphans,
            }),
            now,
        ))
        .await?;

    Ok((report, metrics))
}

/// Reconcile a swarm's state on process shutdown.
///
/// Marks any lease still `Held` as `Expired` so the next startup reclaims and reassigns it.
/// Returns the reconcile report for logging.
pub async fn reconcile_on_shutdown(
    store: &Arc<dyn SwarmStore>,
    config: &Arc<SwarmConfig>,
    now: &str,
) -> Result<ReconcileReport> {
    let leases = LeaseService::new(Arc::clone(store), Arc::clone(config));
    let report = leases.reconcile_on_shutdown(now).await?;

    store
        .append_event(&crate::types::SwarmEvent::new(
            format!("recovery:shutdown:{}", now),
            None,
            None,
            None,
            crate::types::SwarmEventKind::RecoveryAction,
            serde_json::json!({
                "phase": "shutdown",
                "expired": report.expired,
            }),
            now,
        ))
        .await?;

    Ok(report)
}
