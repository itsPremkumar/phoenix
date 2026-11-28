use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct CollaborationPlugin {
    manifest: PluginManifest,
}

impl Default for CollaborationPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl CollaborationPlugin {
    pub const ID: &'static str = "phoenix.collaboration.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("collaboration", "agent_mesh"));
        manifest.capabilities.extend([
            "collaboration.a2a".into(),
            "collaboration.acp".into(),
            "collaboration.agent_card".into(),
        ]);
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for CollaborationPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // `collaboration.a2a.use_core` comes from the plugin settings object.
        // Absence keeps the legacy HTTP dispatch path.
        if let Some(enabled) = phoenix_acp::flags::from_settings(
            context.settings(),
            phoenix_acp::WireProfile::A2aHttp,
        ) {
            phoenix_acp::flags::set_use_core(phoenix_acp::WireProfile::A2aHttp, enabled);
        }
        context
            .register_route(
                "/api/plugins/phoenix.collaboration.core/v1",
                crate::router::create_router(),
            )
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_id_and_route_surface_are_stable() {
        assert_eq!(CollaborationPlugin::ID, "phoenix.collaboration.core");
        assert_eq!(
            format!("/api/plugins/{}/v1", CollaborationPlugin::ID),
            "/api/plugins/phoenix.collaboration.core/v1"
        );
    }

    #[test]
    fn manifest_keeps_its_category_capabilities_and_permissions() {
        let plugin = CollaborationPlugin::new();
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, CollaborationPlugin::ID);
        let category = manifest.category.expect("a category");
        assert_eq!(category.category, "collaboration");
        assert_eq!(category.subcategory, "agent_mesh");
        for capability in [
            "collaboration.a2a",
            "collaboration.acp",
            "collaboration.agent_card",
        ] {
            assert!(manifest.capabilities.iter().any(|item| item == capability));
        }
        assert!(manifest.requested_permissions.contains("routes.register"));
    }
}
