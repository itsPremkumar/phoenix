use std::sync::Arc;

use async_trait::async_trait;
use axum::{
    extract::{Extension, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use phoenix_storage_surrealdb::{UsageRepository, UsageTotals};
use serde_json::{json, Value};

pub fn live_report(
    catalogue: &[String],
    visible: &[String],
    deferred: &[String],
    usage: Option<UsageTotals>,
) -> Value {
    let tool_search = crate::toolsearch::check(catalogue, visible, deferred);
    let search = json!({
        "available": false,
        "engine": "surreal",
        "checks": [{
            "name": "native session index diagnostic",
            "ok": false,
            "detail": "The legacy FTS5 diagnostic has been removed; a native SurrealDB index diagnostic is not yet implemented. Session search itself uses the SurrealDB repository."
        }]
    });
    let provider = crate::provider::check(&crate::provider::FallbackPolicy::default());
    let tokens = crate::tokens::check(&[]);
    let usage = usage
        .map(|totals| {
            json!({
                "input": totals.input_tokens,
                "output": totals.output_tokens,
                "cached": totals.cached_input_tokens,
                "cost_micros": totals.cost_micros,
                // AL-06: the sum covers priced observations only.
                "cost_unknown": totals.cost_unknown,
            })
        })
        .unwrap_or(Value::Null);

    json!({
        "tool_search": tool_search,
        "session_search": search,
        "provider": provider,
        "tokens": tokens,
        "usage": usage,
    })
}

pub struct EvalDiagnosticsPlugin {
    manifest: PluginManifest,
    policy: Arc<RbacPolicy>,
    catalogue: Vec<String>,
    visible: Vec<String>,
    deferred: Vec<String>,
    usage_repository: Arc<dyn UsageRepository>,
}

impl EvalDiagnosticsPlugin {
    pub const ID: &'static str = "phoenix.evals.diagnostics";

    pub fn new(
        policy: RbacPolicy,
        catalogue: Vec<String>,
        visible: Vec<String>,
        deferred: Vec<String>,
        usage_repository: Arc<dyn UsageRepository>,
    ) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("governance", "evaluations"));
        manifest
            .capabilities
            .push("diagnostics.evaluations.read".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self {
            manifest,
            policy: Arc::new(policy),
            catalogue,
            visible,
            deferred,
            usage_repository,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for EvalDiagnosticsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.evals.diagnostics/v1",
                create_router(
                    self.policy.clone(),
                    self.catalogue.clone(),
                    self.visible.clone(),
                    self.deferred.clone(),
                    self.usage_repository.clone(),
                ),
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
struct EvalState {
    policy: Arc<RbacPolicy>,
    catalogue: Arc<Vec<String>>,
    visible: Arc<Vec<String>>,
    deferred: Arc<Vec<String>>,
    usage_repository: Arc<dyn UsageRepository>,
}

fn create_router(
    policy: Arc<RbacPolicy>,
    catalogue: Vec<String>,
    visible: Vec<String>,
    deferred: Vec<String>,
    usage_repository: Arc<dyn UsageRepository>,
) -> Router {
    Router::new()
        .route("/report", get(get_report))
        .with_state(EvalState {
            policy,
            catalogue: Arc::new(catalogue),
            visible: Arc::new(visible),
            deferred: Arc::new(deferred),
            usage_repository,
        })
}

async fn get_report(
    State(state): State<EvalState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, StatusCode> {
    if !state
        .policy
        .allows(&principal, Permission::new(Resource::System, Action::Read))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let usage = state.usage_repository.usage_totals(None).await.ok();
    Ok(Json(live_report(
        &state.catalogue,
        &state.visible,
        &state.deferred,
        usage,
    )))
}

#[cfg(test)]
mod tests {
    #[test]
    fn live_report_keeps_the_tool_search_and_usage_contract() {
        let report = super::live_report(
            &["visible_tool".into(), "deferred_tool".into()],
            &["visible_tool".into()],
            &["deferred_tool".into()],
            None,
        );

        assert_eq!(report["tool_search"]["catalogue"], 2);
        assert_eq!(report["tool_search"]["lost"], serde_json::json!([]));
        assert!(report["usage"].is_null());
        assert_eq!(report["session_search"]["engine"], "surreal");
    }

    #[test]
    fn live_report_discloses_unpriced_usage() {
        let report = super::live_report(
            &[],
            &[],
            &[],
            Some(phoenix_storage_surrealdb::UsageTotals {
                requests: 2,
                failures: 0,
                input_tokens: 100,
                output_tokens: 20,
                cached_input_tokens: 0,
                reasoning_output_tokens: 0,
                cost_micros: 0,
                cost_unknown: true,
            }),
        );

        assert_eq!(report["usage"]["cost_unknown"], true);
        assert!(!report["usage"]["cost_micros"].is_null());
    }
}
