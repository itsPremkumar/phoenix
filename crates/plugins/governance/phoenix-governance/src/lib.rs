#![forbid(unsafe_code)]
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
use phoenix_storage_surrealdb::EstopRepository;
use serde_json::{json, Value};
use std::sync::Arc;

pub use audit::{AuditRecord, AuditService};
pub use effects::{EffectStatus, EffectsLedger, SideEffect};
pub use estop::{EstopController, EstopStatus};
pub use repair::{DiagnosisReport, FailureClass, RepairDiagnostician};
pub use router::{create_router, GovernanceApiState};

/// The governance plugin.
///
/// It holds no stop authority of its own: the emergency stop is the persisted
/// [`EstopRepository`] injected by the host, shared with the API governance
/// routes, the CLI and agent turn admission.
pub struct GovernancePlugin {
    estop: Arc<EstopController>,
}

impl GovernancePlugin {
    pub const ID: &'static str = "phoenix.governance.core";
    pub const SERVICE: &'static str = "phoenix.governance.estop";

    pub fn new(estop_repository: Arc<dyn EstopRepository>) -> Self {
        Self {
            estop: Arc::new(EstopController::new(estop_repository)),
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
        match self.estop.status().await {
            Ok(status) => {
                let content = format!("E-stop engaged: {}", status.engaged);
                let structured = serde_json::to_value(&status).unwrap_or(Value::Null);
                ToolOutput::ok(content).with_structured(structured)
            }
            Err(error) => ToolOutput::error(format!(
                "cannot read the emergency stop: {}",
                error.public_message()
            )),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for GovernancePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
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
        context
            .register_service(Self::SERVICE, self.estop.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(GovernanceEstopTool {
                estop: self.estop.clone(),
            }))
            .map_err(|error| error.to_string())?;
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::create_router(self.estop.clone()),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "governance plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "governance plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        match self.estop.is_engaged().await {
            Ok(true) => Err("Emergency stop active".into()),
            Ok(false) => Ok(()),
            Err(error) => Err(format!(
                "cannot read the emergency stop: {}",
                error.public_message()
            )),
        }
    }
}
