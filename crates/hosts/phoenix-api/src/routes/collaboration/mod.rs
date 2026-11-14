//! Collaboration, Swarms, Teams, and Subagent routes.

pub mod arena;
pub mod assistants;
pub mod capability_mesh;
pub mod council;
pub mod delegation;
pub mod experts;
pub mod group_coordination;
pub mod groups;
pub mod groups_nested;
pub mod live;
pub mod peers;
pub mod subagent_batches;
pub mod supervision;
pub mod teams;

use crate::AppState;
use async_trait::async_trait;
use axum::Router;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

/// Phoenix Collaboration API Plugin (`phoenix.api.collaboration`).
#[derive(Default)]
pub struct CollaborationApiPlugin;

impl CollaborationApiPlugin {
    pub const ID: &'static str = "phoenix.api.collaboration";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for CollaborationApiPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("agents", "collaboration"));
        manifest.capabilities.extend([
            "collaboration.batches".into(),
            "collaboration.supervision".into(),
            "collaboration.delegation".into(),
            "collaboration.groups".into(),
            "collaboration.teams".into(),
            "collaboration.council".into(),
            "collaboration.experts".into(),
            "collaboration.peers".into(),
            "collaboration.arena".into(),
            "collaboration.mesh".into(),
        ]);
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Collaboration API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Collaboration API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(subagent_batches::router())
        .merge(supervision::router())
        .merge(delegation::router())
        .merge(groups::router())
        .merge(groups_nested::router())
        .merge(group_coordination::router())
        .merge(teams::router())
        .merge(council::router())
        .merge(experts::router())
        .merge(peers::router())
        .merge(assistants::router())
        .merge(arena::router())
        .merge(capability_mesh::router())
}
