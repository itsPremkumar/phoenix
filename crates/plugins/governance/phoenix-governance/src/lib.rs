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
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest};
use serde_json::{json, Value};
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
    pub const SERVICE: &'static str = "phoenix.governance.estop";

    pub fn new() -> Self {
        Self {
            estop: Arc::new(EstopController::new()),
        }
    }

    pub fn estop(&self) -> Arc<EstopController> {
        self.estop.clone()
    }
}

struct GovernanceEstopTool {
    estop: Arc<EstopController>,
}

#[async_trait]
impl PhoenixTool for GovernanceEstopTool {
    fn plugin_id(&self) -> &str {
        GovernancePlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "governance_estop_status",
            "Check the emergency stop (e-stop) circuit breaker status in Phoenix Governance.",
            json!({
                "type": "object",
                "properties": {}
            }),
            RiskLevel::ReadOnly,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 2048;
        spec.categories = vec!["governance".into(), "safety".into()];
        spec
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        let status = self.estop.status();
        ToolOutput::ok(format!("E-stop engaged: {}", status.engaged))
            .with_structured(serde_json::to_value(status).unwrap_or_default())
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
        manifest.requested_permissions.extend([
            "system.governance".into(),
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let _ = context.register_service(Self::SERVICE, self.estop.clone());
        let _ = context.register_tool(Arc::new(GovernanceEstopTool {
            estop: self.estop.clone(),
        }));
        // The emergency-stop HTTP surface is plugin-owned and shares this plugin's own
        // controller; the API host mounts the contribution behind its shared transport policy.
        if let Err(error) = context.register_route(
            format!("/api/plugins/{}/v1", Self::ID),
            crate::create_router(self.estop.clone()),
        ) {
            tracing::warn!(plugin = Self::ID, %error, "the governance route surface was not mounted");
        }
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
