use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::acceptance::{
    AcceptanceTaskVerifier, CommandRecipe, CommandRecipeCollector, NoEvidenceCollector,
    TaskEvidenceCollector,
};

pub struct AcceptanceVerifierPlugin {
    manifest: PluginManifest,
    verifier: Arc<AcceptanceTaskVerifier>,
    evidence_source: &'static str,
}

impl AcceptanceVerifierPlugin {
    pub const ID: &'static str = "phoenix.verifier.acceptance";
    pub const SERVICE: &'static str = "phoenix.verifier.acceptance.task_verifier";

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

    #[test]
    fn acceptance_plugin_id_and_service_are_unchanged() {
        assert_eq!(AcceptanceVerifierPlugin::ID, "phoenix.verifier.acceptance");
        assert_eq!(
            AcceptanceVerifierPlugin::SERVICE,
            "phoenix.verifier.acceptance.task_verifier"
        );
        let plugin = AcceptanceVerifierPlugin::new(std::env::temp_dir(), Vec::new())
            .expect("the fail-closed verifier builds");
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, "phoenix.verifier.acceptance");
        assert_eq!(
            manifest.capabilities,
            vec!["verifier.acceptance".to_string()]
        );
        assert!(manifest.requested_permissions.contains("services.register"));
        // No HTTP route has ever been registered by this plugin; only the
        // verifier seam and service are provided.
        assert!(!manifest.requested_permissions.contains("routes.register"));
    }
}
