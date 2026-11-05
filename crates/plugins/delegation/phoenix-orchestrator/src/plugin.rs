//! Plugin-owned `verifier` seam provider: independent acceptance evidence for
//! agent and Kanban task completion.
//!
//! The operator configures acceptance criteria and recipes on the host side; the
//! model never certifies its own output. When no recipes are configured the
//! provider stays mounted and reports zero evidence, so verification stays
//! fail-closed instead of silently passing.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::acceptance::{
    AcceptanceTaskVerifier, CommandRecipe, CommandRecipeCollector, NoEvidenceCollector,
    TaskEvidenceCollector,
};

/// The acceptance verifier plugin.
///
/// Provides the host's `verifier` seam (contract version 1) and publishes the
/// concrete verifier the orchestrator worker composes with. A host without an
/// active provider mounts no acceptance evidence at all, and callers that
/// require verification must fail closed rather than auto-complete.
pub struct AcceptanceVerifierPlugin {
    manifest: PluginManifest,
    verifier: Arc<AcceptanceTaskVerifier>,
    evidence_source: &'static str,
}

impl AcceptanceVerifierPlugin {
    /// Stable plugin identity.
    pub const ID: &'static str = "phoenix.verifier.acceptance";
    /// Service key publishing the `AcceptanceTaskVerifier` this plugin mounts.
    pub const SERVICE: &'static str = "phoenix.verifier.acceptance.task_verifier";

    /// Build the verifier from the operator's accepted-recipe configuration.
    ///
    /// `verification_root` is canonicalized by [`CommandRecipeCollector`]; invalid
    /// recipes fail before the host activates, matching configuration-time failure
    /// rather than a runtime silent fallback.
    pub fn new(verification_root: PathBuf, recipes: Vec<CommandRecipe>) -> Result<Self> {
        let (collector, evidence_source): (Arc<dyn TaskEvidenceCollector>, &'static str) =
            if recipes.is_empty() {
                (
                    Arc::new(NoEvidenceCollector),
                    "phoenix.no_evidence_configured",
                )
            } else {
                (
                    Arc::new(CommandRecipeCollector::new(&verification_root, recipes)?),
                    "phoenix.configured_command_recipes",
                )
            };
        let verifier = Arc::new(AcceptanceTaskVerifier::new(collector, evidence_source)?);
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("delegation", "verifier"));
        manifest.capabilities.push("verifier.acceptance".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Ok(Self {
            manifest,
            verifier,
            evidence_source,
        })
    }

    /// The mounted evidence source: zero evidence unless the operator configured recipes.
    pub fn evidence_source(&self) -> &'static str {
        self.evidence_source
    }
}

#[async_trait]
impl PhoenixPlugin for AcceptanceVerifierPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // The host owns the seam definition; this plugin provides the capability. A host
        // that cannot supervise seam bindings must refuse activation, not silently skip it.
        let kernel = context
            .kernel()
            .ok_or_else(|| "this host does not supervise capability seams".to_string())?;
        kernel
            .seams
            .provide("verifier", Self::ID)
            .map_err(|error| error.to_string())?;
        context
            .register_service(Self::SERVICE, self.verifier.clone())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_recipes_mounts_the_fail_closed_collector() {
        let plugin = AcceptanceVerifierPlugin::new(std::env::temp_dir(), Vec::new())
            .expect("the fail-closed verifier builds");
        assert_eq!(plugin.evidence_source(), "phoenix.no_evidence_configured");
        assert_eq!(
            plugin.manifest.requested_permissions.len(),
            1,
            "the provider requests only service registration"
        );
    }
}
