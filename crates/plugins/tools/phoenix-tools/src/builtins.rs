//! The built-in tool families the hosted registry does not own.
//!
//! The hosted registry starts from the opt-in web and browser specs. The rest of
//! the built-in catalogue is built by the filesystem plugin, which keeps the
//! filesystem surface — nine tools — so the other families were implemented and
//! policy-gated but never registered: the model never saw them and could not
//! call them.
//!
//! These bundles expose those families, one plugin per family, so each has its
//! own identity, its own lifecycle and its own configuration boundary. The tool
//! implementations are not duplicated: the bundle builds the same operator-policy
//! catalogue the filesystem plugin builds and hands the named tools to the host,
//! so the policy, the path jail, the approval gates and the audit hooks are the
//! ones the operator configured.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::ToolOutput;
use phoenix_plugins::{PhoenixPlugin, PhoenixTool, PluginContext, PluginManifest};
use serde_json::Value;

use crate::{ToolPolicyConfig, ToolRegistry, ToolSpec};

/// A built-in catalogue tool offered to the host as a plugin tool.
///
/// The host dispatcher has already enforced the policy, the mode, the schema and
/// the approval before the call arrives here, so the tool simply runs the
/// catalogue's own implementation.
struct DelegatedBuiltinTool {
    plugin_id: String,
    registry: Arc<ToolRegistry>,
    spec: ToolSpec,
}

#[async_trait]
impl PhoenixTool for DelegatedBuiltinTool {
    fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        self.registry.execute(&self.spec.name, arguments).await
    }
}

/// A plugin that exposes a named group of the built-in catalogue.
pub struct BuiltinToolBundlePlugin {
    manifest: PluginManifest,
    registry: Arc<ToolRegistry>,
    tools: Vec<ToolSpec>,
}

impl BuiltinToolBundlePlugin {
    /// Build the bundle over the named tools.
    ///
    /// A tool the operator's policy does not offer is not registered: the bundle
    /// exposes what the policy allows, not what the catalogue contains. The
    /// catalogue's own gates apply — the code index needs a workspace, the
    /// mixture needs two models, the desktop control needs the operator's
    /// opt-in — so when the policy allows none of the named tools there is no
    /// bundle to register. `None` says the family is off, and the operator's
    /// configuration says why.
    pub fn new(
        id: impl Into<String>,
        category: impl Into<String>,
        subcategory: impl Into<String>,
        tools: &[&str],
        config: &ToolPolicyConfig,
    ) -> Result<Option<Self>, String> {
        let id = id.into();
        let registry = Arc::new(ToolRegistry::with_policy(config)?);
        let offered = registry
            .registered_specs()
            .into_iter()
            .filter(|spec| tools.iter().any(|name| *name == spec.name))
            .collect::<Vec<_>>();
        if offered.is_empty() {
            return Ok(None);
        }
        let mut manifest = PluginManifest::new(id.clone(), env!("CARGO_PKG_VERSION"));
        manifest.category = Some(phoenix_plugins::PluginCategory::new(category, subcategory));
        manifest
            .requested_permissions
            .insert("tools.register".into());
        manifest.capabilities = offered
            .iter()
            .map(|spec| format!("tool.{}", spec.name))
            .collect();
        Ok(Some(Self {
            manifest,
            registry,
            tools: offered,
        }))
    }

    /// The names this bundle offers, for the host's inventory.
    pub fn tool_names(&self) -> Vec<String> {
        self.tools.iter().map(|spec| spec.name.clone()).collect()
    }
}

#[async_trait]
impl PhoenixPlugin for BuiltinToolBundlePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let plugin_id = self.manifest.id.clone();
        for spec in &self.tools {
            context
                .register_tool(Arc::new(DelegatedBuiltinTool {
                    plugin_id: plugin_id.clone(),
                    registry: self.registry.clone(),
                    spec: spec.clone(),
                }))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// The code index and the capability report: the tools that read the workspace.
pub const CODE_FAMILY: &[&str] = &["code_index", "capability"];
/// The image viewer.
pub const VIEW_FAMILY: &[&str] = &["view_image"];
/// The git shadow checkpoints.
pub const CHECKPOINT_FAMILY: &[&str] = &["checkpoint"];
/// The mixture of models and the council.
pub const MODELS_FAMILY: &[&str] = &["mixture", "council"];
/// The desktop control.
pub const COMPUTER_FAMILY: &[&str] = &["computer_observe", "computer_act"];
/// The staged research pipeline.
pub const RESEARCH_FAMILY: &[&str] = &["deep_research"];
/// The workspace verbs and the pure-text helpers.
///
/// The filesystem plugin keeps the reading and writing surface; these are the
/// rest of the workspace toolkit.
pub const WORKSPACE_FAMILY: &[&str] = &[
    "fs_stat",
    "fs_move",
    "fs_delete",
    "fs_checksum",
    "text_hash",
    "text_json_query",
    "text_regex",
    "time_now",
    "uuid_generate",
    "url_inspect",
];
/// The session search and the plan.
pub const SESSION_FAMILY: &[&str] = &["session_search", "update_plan"];
/// The skill library.
pub const LIBRARY_FAMILY: &[&str] = &["skill"];
/// The scheduler.
pub const SCHEDULE_FAMILY: &[&str] = &["cronjob_manage"];
/// The multi-agent family.
pub const AGENT_FAMILY: &[&str] = &["list_agents", "send_message"];

#[cfg(test)]
mod tests {
    use super::*;

    /// A policy with one workspace root, which is what the workspace tools need.
    fn policy_with_workspace() -> ToolPolicyConfig {
        ToolPolicyConfig {
            roots: vec![std::path::PathBuf::from("C:\\workspace")],
            ..Default::default()
        }
    }

    #[test]
    fn the_code_family_is_offered_when_there_is_a_workspace() {
        let bundle = BuiltinToolBundlePlugin::new(
            "phoenix.tools.code",
            "tools",
            "code",
            CODE_FAMILY,
            &policy_with_workspace(),
        )
        .expect("the bundle builds")
        .expect("the family has tools to offer");
        assert!(
            bundle.tool_names().iter().any(|name| name == "code_index"),
            "the code index must be offered: {:?}",
            bundle.tool_names()
        );
    }

    #[test]
    fn a_family_the_policy_does_not_offer_is_not_registered() {
        // The desktop control moves the operator's real pointer, so it is opt-in.
        // With no opt-in the family has nothing to offer, and there is no plugin.
        let bundle = BuiltinToolBundlePlugin::new(
            "phoenix.tools.computer",
            "tools",
            "computer",
            COMPUTER_FAMILY,
            &ToolPolicyConfig::default(),
        )
        .expect("the bundle builds");
        assert!(
            bundle.is_none(),
            "the desktop control needs the operator's opt-in"
        );
    }

    #[test]
    fn the_mixture_family_needs_two_models() {
        let mut config = policy_with_workspace();
        config.mixture_models = vec!["one".to_string()];
        let bundle = BuiltinToolBundlePlugin::new(
            "phoenix.tools.models",
            "tools",
            "models",
            MODELS_FAMILY,
            &config,
        )
        .expect("the bundle builds");
        assert!(bundle.is_none(), "a mixture of one model is just a call");

        config.mixture_models = vec!["one".to_string(), "two".to_string()];
        let bundle = BuiltinToolBundlePlugin::new(
            "phoenix.tools.models",
            "tools",
            "models",
            MODELS_FAMILY,
            &config,
        )
        .expect("the bundle builds")
        .expect("two models are a mixture");
        assert!(bundle.tool_names().iter().any(|name| name == "mixture"));
        assert!(bundle.tool_names().iter().any(|name| name == "council"));
    }
}

