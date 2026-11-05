//! Plugin-owned API surface for the workspace learning graph.

use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use axum::{
    extract::{Extension, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use serde_json::{json, Value};

/// Lifecycle-managed owner of the learning graph endpoint.
pub struct LearningGraphPlugin {
    manifest: PluginManifest,
    policy: Arc<RbacPolicy>,
    workspace_root: Option<PathBuf>,
}

impl LearningGraphPlugin {
    pub const ID: &'static str = "phoenix.learning.graph";

    pub fn new(policy: RbacPolicy, workspace_root: Option<PathBuf>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("learning", "graph"));
        manifest.capabilities.push("learning.graph.read".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self {
            manifest,
            policy: Arc::new(policy),
            workspace_root,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for LearningGraphPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.learning.graph/v1",
                create_router(self.policy.clone(), self.workspace_root.clone()),
            )
            .map_err(|error| error.to_string())
    }

    async fn deactivate(&self) -> Result<(), String> {
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone)]
struct LearningGraphState {
    policy: Arc<RbacPolicy>,
    workspace_root: Option<PathBuf>,
}

fn create_router(policy: Arc<RbacPolicy>, workspace_root: Option<PathBuf>) -> Router {
    Router::new()
        .route("/graph", get(get_learning_graph))
        .with_state(LearningGraphState {
            policy,
            workspace_root,
        })
}

async fn get_learning_graph(
    State(state): State<LearningGraphState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, StatusCode> {
    if !state.policy.allows(
        &principal,
        Permission::new(Resource::Memories, Action::Read),
    ) {
        return Err(StatusCode::FORBIDDEN);
    }
    let Some(root) = state.workspace_root else {
        return Ok(Json(json!({
            "data": {"nodes": [], "edges": [], "stats": {}}
        })));
    };
    let graph = tokio::task::spawn_blocking(move || crate::workspace_learning_graph(&root))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({"data": graph})))
}
