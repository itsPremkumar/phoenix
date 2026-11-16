use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::Result;
use crate::lease::{LeaseService, ReconcileReport};
use crate::storage::SwarmStore;
use crate::telemetry::{SwarmMetrics, Telemetry};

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
