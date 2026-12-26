use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::ToolOutput;
use phoenix_plugins::{PhoenixPlugin, PhoenixTool, PluginContext, PluginManifest};
use serde_json::Value;

use crate::{ToolPolicyConfig, ToolRegistry, ToolSpec};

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

pub struct BuiltinToolBundlePlugin {
    manifest: PluginManifest,
    registry: Arc<ToolRegistry>,
    tools: Vec<ToolSpec>,
}

impl BuiltinToolBundlePlugin {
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

pub const CODE_FAMILY: &[&str] = &["code_index", "capability"];
pub const VIEW_FAMILY: &[&str] = &["view_image"];
pub const CHECKPOINT_FAMILY: &[&str] = &["checkpoint"];
pub const MODELS_FAMILY: &[&str] = &["mixture", "council"];
pub const COMPUTER_FAMILY: &[&str] = &["computer_observe", "computer_act"];
/// The desktop control family, available with the `desktop` feature.
///
/// Only the tools `phoenix-desktop-control` implements today are advertised:
/// the session (`computer_session_*`) and annotation tools join the family
/// when their implementations land, never before.
#[cfg(feature = "desktop")]
pub const DESKTOP_FAMILY: &[&str] = &["computer_observe", "computer_act"];
/// The browser family is opt-in through `[tools] browser`; the names come from
/// the browser crate itself so a newly added browser tool cannot be omitted.
pub const BROWSER_FAMILY: &[&str] = crate::browser::ALL_TOOLS;
pub const RESEARCH_FAMILY: &[&str] = &["deep_research"];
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
pub const SESSION_FAMILY: &[&str] = &["session_search", "update_plan"];
pub const LIBRARY_FAMILY: &[&str] = &["skill"];
pub const SCHEDULE_FAMILY: &[&str] = &["cronjob_manage"];
pub const AGENT_FAMILY: &[&str] = &["list_agents", "send_message"];

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn the_browser_family_is_offered_only_when_browser_is_enabled() {
        let config = ToolPolicyConfig {
            browser_enabled: true,
            ..Default::default()
        };
        let bundle = BuiltinToolBundlePlugin::new(
            "phoenix.tools.browser",
            "tools",
            "browser",
            BROWSER_FAMILY,
            &config,
        )
        .expect("the bundle builds")
        .expect("the browser family has tools to offer");
        assert!(
            bundle
                .tool_names()
                .iter()
                .any(|name| name == "browser_navigate"),
            "browser_navigate must be mounted: {:?}",
            bundle.tool_names()
        );

        let disabled = BuiltinToolBundlePlugin::new(
            "phoenix.tools.browser",
            "tools",
            "browser",
            BROWSER_FAMILY,
            &ToolPolicyConfig::default(),
        )
        .expect("the bundle builds");
        assert!(
            disabled.is_none(),
            "no browser tool may be offered without the operator's opt-in"
        );
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn the_desktop_family_names_only_the_implemented_control_tools() {
        // The control plugin registers exactly these two tools today; the
        // session and annotation names must not be advertised before they
        // exist.
        assert_eq!(DESKTOP_FAMILY, &["computer_observe", "computer_act"]);
        assert_eq!(crate::desktop::PLUGIN_ID, "phoenix.desktop.control");
    }
}
