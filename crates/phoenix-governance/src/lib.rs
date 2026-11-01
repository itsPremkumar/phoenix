//! Phoenix Governance & Safety Plugin (`phoenix.governance.core`).
//!
//! Provides tamper-evident audit trails, external side-effects reconciliation,
//! emergency stop (e-stop) circuit breakers, runtime invariant verification,
//! and automated failure repair diagnosis.

pub mod audit;
pub mod effects;
pub mod estop;
pub mod repair;
pub mod router;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    HealthStatus, LifecycleState, PhoenixPlugin, PluginCategory, PluginContext, PluginError,
    PluginManifest,
};
use std::sync::Arc;

pub use audit::{AuditRecord, AuditService};
pub use effects::{EffectStatus, EffectsLedger, SideEffect};
pub use estop::{EstopController, EstopStatus};
pub use repair::{DiagnosisReport, FailureClass, RepairDiagnostician};
pub use router::{create_router, GovernanceApiState};

pub struct GovernancePlugin {
    estop: Arc<EstopController>,
}

impl Default for GovernancePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl GovernancePlugin {
    pub const ID: &'static str = "phoenix.governance.core";

    pub fn new() -> Self {
        Self {
            estop: Arc::new(EstopController::new()),
        }
    }

    pub fn estop(&self) -> Arc<EstopController> {
        self.estop.clone()
    }
}

#[async_trait]
impl PhoenixPlugin for GovernancePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID.to_string(),
            name: "Phoenix Governance & Resilience Engine".into(),
            version: "0.1.0".into(),
            category: PluginCategory::System,
            capabilities: vec![
                "audit.tamper_evident".into(),
                "estop.circuit_breaker".into(),
                "effects.ledger".into(),
                "repair.taxonomy".into(),
            ],
            requested_permissions: vec!["system:governance", "system:estop"],
        }
    }

    async fn init(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "governance plugin initialized");
        Ok(())
    }

    async fn start(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "governance plugin active");
        Ok(())
    }

    async fn stop(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "governance plugin stopped");
        Ok(())
    }

    async fn health(&self) -> Result<HealthStatus, PluginError> {
        Ok(HealthStatus {
            state: LifecycleState::Running,
            healthy: true,
            message: if self.estop.is_engaged() {
                Some("Emergency stop active".into())
            } else {
                Some("All safety invariants green".into())
            },
        })
    }
}
