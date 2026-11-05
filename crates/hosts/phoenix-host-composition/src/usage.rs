//! Durable provider-usage accounting.
//!
//! The model router reports one observation per provider request. This sink persists each
//! observation and folds it into the owning run's aggregates in a single transaction, so the
//! usage journal and the run row can never disagree.

use async_trait::async_trait;
use phoenix_models::{UsageRecord as ProviderUsage, UsageSink};
use phoenix_storage_surrealdb::{
    OwnedResource, OwnershipRepository, Store, UsageRecord, UsageRepository,
};
use std::sync::Arc;

pub struct StoreUsageSink {
    usage: Arc<dyn UsageRepository>,
    ownership: Arc<dyn OwnershipRepository>,
}

impl StoreUsageSink {
    pub fn new(store: Store) -> Self {
        Self {
            usage: store.repositories().usage.clone(),
            ownership: store.repositories().ownership.clone(),
        }
    }

    pub fn with_repositories(
        usage: Arc<dyn UsageRepository>,
        ownership: Arc<dyn OwnershipRepository>,
    ) -> Self {
        Self { usage, ownership }
    }
}

#[async_trait]
impl UsageSink for StoreUsageSink {
    async fn record(&self, rec: ProviderUsage) {
        let record = UsageRecord {
            id: phoenix_core::EventId::new().to_string(),
            ts: chrono::Utc::now().to_rfc3339(),
            provider: rec.provider,
            model: rec.model,
            run_id: rec.run_id,
            input_tokens: rec.usage.input_tokens as i64,
            output_tokens: rec.usage.output_tokens as i64,
            cached: rec.usage.cached_input_tokens.map(|value| value as i64),
            reasoning: rec.usage.reasoning_tokens.map(|value| value as i64),
            cost_micros: (rec.usage.cost_usd().unwrap_or(0.0) * 1_000_000.0)
                .round()
                .max(0.0) as i64,
            latency_ms: rec.latency_ms as i64,
            ok: rec.ok,
            error_kind: rec.error_kind,
        };
        // Requests may belong to different authenticated owners even though the router
        // is installation-scoped. Rebind to the authoritative run owner; the adapter's
        // transaction still fences the write against that owner.
        let usage = if let Some(run_id) = record.run_id.as_deref() {
            match self
                .ownership
                .resource_owner(OwnedResource::Runs, run_id)
                .await
            {
                Ok(Some(owner)) if !owner.trim().is_empty() => self.usage.scoped_to(&owner),
                Ok(_) => {
                    tracing::warn!(
                        run_id,
                        "provider usage has no owning run; accounting was not written"
                    );
                    return;
                }
                Err(error) => {
                    tracing::warn!(run_id, %error, "could not resolve provider-usage owner");
                    return;
                }
            }
        } else {
            self.usage.clone()
        };
        // One observation equals one model call attributed to the run; failed calls count as a
        // step but contribute no tokens or cost.
        if let Err(error) = usage.apply_provider_usage(&record, 1).await {
            tracing::warn!(%error, "failed to persist provider usage");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{RunId, ThreadId, Usage};
    use phoenix_storage_surrealdb::Store;

    #[tokio::test]
    async fn sink_persists_observations_and_folds_them_into_the_run() {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_in_memory("installation")
                .await
                .unwrap();
        let store = repositories.store_for_owner("user-owner");
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store
            .repositories()
            .runs
            .create_run_with_parent(run, thread, "measure", None)
            .await
            .unwrap();

        let sink = StoreUsageSink::with_repositories(repositories.usage, repositories.ownership);
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            latency_ms: 42,
            ok: true,
            error_kind: None,
            usage: Usage {
                input_tokens: 1_000,
                output_tokens: 250,
                cached_input_tokens: Some(100),
                reasoning_tokens: None,
                reported_cost_usd: None,
                estimated_cost_usd: Some(0.0125),
            },
        })
        .await;
        // A failed call still records a step with no tokens or cost.
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            latency_ms: 5,
            ok: false,
            error_kind: Some("unavailable".into()),
            usage: Usage::default(),
        })
        .await;

        let row = store.get_run(run).await.unwrap().unwrap();
        assert_eq!(row.tokens_in, 1_000);
        assert_eq!(row.tokens_out, 250);
        assert_eq!(row.cost_micros, 12_500);
        assert_eq!(row.steps, 2);
        assert_eq!(row.model.as_deref(), Some("gpt-4o"));

        let totals = store.usage_totals(Some(run.to_string())).await.unwrap();
        assert_eq!(totals.requests, 2);
        assert_eq!(totals.failures, 1);
        assert_eq!(totals.cost_micros, 12_500);

        let records = store
            .list_usage_records(Some(run.to_string()), 10)
            .await
            .unwrap();
        assert_eq!(records.len(), 2);
        assert!(records.iter().any(|record| record.cached == Some(100)));
    }
}
