use std::{str::FromStr, sync::Arc};

use async_trait::async_trait;
use axum::{
    extract::{Extension, Query, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use phoenix_core::RunId;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use phoenix_storage_surrealdb::{RunRepository, UsageRecord, UsageRepository, UsageTotals};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn usage_response_json(
    run_id: Option<String>,
    totals: UsageTotals,
    records: Vec<UsageRecord>,
) -> Value {
    json!({
        "scope": {"run_id": run_id},
        "totals": {
            "requests": totals.requests,
            "failures": totals.failures,
            "input_tokens": totals.input_tokens,
            "output_tokens": totals.output_tokens,
            "cost_micros": totals.cost_micros,
            "cost_unknown": totals.cost_unknown,
        },
        "data": records.into_iter().map(|record| json!({
            "id": record.id, "ts": record.ts, "provider": record.provider, "model": record.model,
            "run_id": record.run_id, "input_tokens": record.input_tokens,
            "output_tokens": record.output_tokens, "cached": record.cached,
            "reasoning": record.reasoning, "cost_micros": record.cost_micros,
            "cost_unknown": record.cost_unknown,
            "latency_ms": record.latency_ms, "ok": record.ok, "error_kind": record.error_kind,
        })).collect::<Vec<_>>(),
    })
}

pub struct UsagePlugin {
    manifest: PluginManifest,
    policy: Arc<RbacPolicy>,
    usage_repository: Arc<dyn UsageRepository>,
    run_repository: Arc<dyn RunRepository>,
}

impl UsagePlugin {
    pub const ID: &'static str = "phoenix.models.usage";

    pub fn new(
        policy: RbacPolicy,
        usage_repository: Arc<dyn UsageRepository>,
        run_repository: Arc<dyn RunRepository>,
    ) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("models", "usage"));
        manifest.capabilities.push("models.usage.read".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self {
            manifest,
            policy: Arc::new(policy),
            usage_repository,
            run_repository,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for UsagePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.models.usage/v1",
                create_router(
                    self.policy.clone(),
                    self.usage_repository.clone(),
                    self.run_repository.clone(),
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
struct UsageState {
    policy: Arc<RbacPolicy>,
    usage_repository: Arc<dyn UsageRepository>,
    run_repository: Arc<dyn RunRepository>,
}

#[derive(Deserialize)]
struct UsageQuery {
    run_id: Option<String>,
    limit: Option<usize>,
}

fn create_router(
    policy: Arc<RbacPolicy>,
    usage_repository: Arc<dyn UsageRepository>,
    run_repository: Arc<dyn RunRepository>,
) -> Router {
    Router::new()
        .route("/usage", get(list_usage))
        .with_state(UsageState {
            policy,
            usage_repository,
            run_repository,
        })
}

async fn list_usage(
    State(state): State<UsageState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<UsageQuery>,
) -> Result<Json<Value>, StatusCode> {
    if !state
        .policy
        .allows(&principal, Permission::new(Resource::Models, Action::Read))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let run_filter = match query.run_id.as_deref() {
        None => None,
        Some(raw) => Some(
            RunId::from_str(raw)
                .map_err(|_| StatusCode::BAD_REQUEST)?
                .to_string(),
        ),
    };

    let (usage_repository, run_repository) = if principal.can_own_resources() {
        let owner = principal.id.to_string();
        (
            state.usage_repository.scoped_to(&owner),
            state.run_repository.scoped_to(&owner),
        )
    } else {
        (state.usage_repository, state.run_repository)
    };

    if let (Some(run_id), true) = (run_filter.as_deref(), principal.can_own_resources()) {
        let run_id = RunId::from_str(run_id).map_err(|_| StatusCode::BAD_REQUEST)?;
        match run_repository.get_run(run_id).await {
            Ok(Some(_)) => {}
            Ok(None) => return Err(StatusCode::FORBIDDEN),
            Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
        }
    }

    let totals = usage_repository
        .usage_totals(run_filter.clone())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let records = usage_repository
        .list_usage_records(run_filter.clone(), limit)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(usage_response_json(run_filter, totals, records)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_response_keeps_the_compatibility_envelope() {
        let report = usage_response_json(None, UsageTotals::default(), Vec::new());
        assert_eq!(report["scope"]["run_id"], Value::Null);
        assert_eq!(report["totals"]["requests"], 0);
        assert_eq!(report["data"], json!([]));
    }

    /// AL-06: an unpriced observation must be visible as unknown in the API
    /// JSON instead of a measured `0`.
    #[test]
    fn an_unpriced_record_is_disclosed_as_cost_unknown() {
        let record = UsageRecord {
            id: "u1".into(),
            ts: "2026-11-27T00:00:00Z".into(),
            provider: "p".into(),
            model: "unpriced-model".into(),
            run_id: None,
            input_tokens: 10,
            output_tokens: 5,
            cached: None,
            reasoning: None,
            cost_micros: None,
            cost_unknown: true,
            latency_ms: 1,
            ok: true,
            error_kind: None,
        };
        let report = usage_response_json(
            None,
            UsageTotals {
                cost_unknown: true,
                ..Default::default()
            },
            vec![record],
        );
        assert_eq!(report["totals"]["cost_micros"], 0);
        assert_eq!(report["totals"]["cost_unknown"], true);
        assert_eq!(report["data"][0]["cost_micros"], Value::Null);
        assert_eq!(report["data"][0]["cost_unknown"], true);
    }
}
