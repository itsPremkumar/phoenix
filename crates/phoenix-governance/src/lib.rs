//! Phoenix Governance & Safety Plugin (`phoenix.governance.core`).
#![allow(unused_imports, dead_code)]
//!
//! Provides tamper-evident audit trails, external side-effects reconciliation,
//! emergency stop (e-stop) circuit breakers, runtime invariant verification,
//! and automated failure repair diagnosis.

pub mod audit;
pub mod contracts;
pub mod effects;
pub mod estop;
pub mod evidence;
pub mod goal_integrity;
pub mod invariants;
pub mod repair;
pub mod router;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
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
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("system", "governance"));
        manifest.capabilities.extend([
            "audit.tamper_evident".into(),
            "estop.circuit_breaker".into(),
            "effects.ledger".into(),
            "repair.taxonomy".into(),
        ]);
        manifest.requested_permissions.insert("system.governance".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "governance plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "governance plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        if self.estop.is_engaged() {
            Err("Emergency stop active".into())
        } else {
            Ok(())
        }
    }
}
