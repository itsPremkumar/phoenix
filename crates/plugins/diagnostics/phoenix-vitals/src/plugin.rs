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

pub struct VitalsPlugin {
    manifest: PluginManifest,
    policy: Arc<RbacPolicy>,
    watched_path: PathBuf,
}

impl std::fmt::Debug for VitalsPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VitalsPlugin")
            .field("manifest", &self.manifest)
            .field("watched_path", &self.watched_path)
            .finish_non_exhaustive()
    }
}

impl VitalsPlugin {
    pub const ID: &'static str = "phoenix.diagnostics.vitals";
    #[must_use]
    pub fn new(policy: RbacPolicy, watched_path: PathBuf) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("diagnostics", "vitals"));
        manifest.capabilities.push("diagnostics.vitals.read".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self {
            manifest,
            policy: Arc::new(policy),
            watched_path,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for VitalsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.diagnostics.vitals/v1",
                create_router(self.policy.clone(), self.watched_path.clone()),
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
struct VitalsState {
    policy: Arc<RbacPolicy>,
    watched_path: PathBuf,
}

fn create_router(policy: Arc<RbacPolicy>, watched_path: PathBuf) -> Router {
    Router::new()
        .route("/status", get(get_vitals))
        .with_state(VitalsState {
            policy,
            watched_path,
        })
}

async fn get_vitals(
    State(state): State<VitalsState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, StatusCode> {
    if !state
        .policy
        .allows(&principal, Permission::new(Resource::System, Action::Read))
    {
        return Err(StatusCode::FORBIDDEN);
    }

    let watched_path = state.watched_path;
    let sampled = tokio::task::spawn_blocking(move || {
        (
            crate::disk_space(&watched_path),
            crate::memory_usage(),
            crate::cpu_usage(),
            crate::process_exists(std::process::id()),
        )
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (disk, memory, cpu, process_alive) = sampled;

    Ok(Json(json!({
        "collected_at": chrono::Utc::now().to_rfc3339(),
        "pid": std::process::id(),
        "process_alive": process_alive,
        "disk": disk,
        "memory": memory,
        "cpu": cpu,
    })))
}
