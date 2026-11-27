use async_trait::async_trait;
use phoenix_core::{EventId, Severity};
use phoenix_models::{UsageRecord as ProviderUsage, UsageSink};
use phoenix_storage_surrealdb::{
    EventRow, OwnedResource, OwnershipRepository, RunRepository, Store, UsageRecord, UsageRepository,
};
use serde_json::json;
use std::sync::Arc;

pub struct StoreUsageSink {
    usage: Arc<dyn UsageRepository>,
    ownership: Arc<dyn OwnershipRepository>,
    /// When present, persistence failures and unpriced observations are
    /// disclosed on the run itself rather than only in the server log.
    runs: Option<Arc<dyn RunRepository>>,
}

impl StoreUsageSink {
    pub fn new(store: Store) -> Self {
        Self {
            usage: store.repositories().usage.clone(),
            ownership: store.repositories().ownership.clone(),
            runs: Some(store.repositories().runs.clone()),
        }
    }

    pub fn with_repositories(
        usage: Arc<dyn UsageRepository>,
        ownership: Arc<dyn OwnershipRepository>,
    ) -> Self {
        // Callers that compose repositories explicitly do not supply a run
        // repository; diagnostics still go to the structured log.
        Self {
            usage,
            ownership,
            runs: None,
        }
    }

    /// Use this when the caller already injects repositories and wants
    /// failures/unknown cost disclosed on the run as well as in the log.
    pub fn with_repositories_and_runs(
        usage: Arc<dyn UsageRepository>,
        ownership: Arc<dyn OwnershipRepository>,
        runs: Arc<dyn RunRepository>,
    ) -> Self {
        Self {
            usage,
            ownership,
            runs: Some(runs),
        }
    }

    async fn append_diagnostic(
        &self,
        owner: &str,
        run_id: &str,
        kind: &str,
        message: &str,
        detail: serde_json::Value,
    ) {
        let Some(runs) = self.runs.as_ref() else {
            return;
        };
        let event = EventRow {
            id: EventId::new().to_string(),
            run_id: run_id.to_string(),
            seq: 0,
            kind: kind.to_string(),
            severity: Severity::Warn.as_str().into(),
            message: message.to_string(),
            payload: detail.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        if let Err(error) = runs.scoped_to(owner).append_event(&event).await {
            tracing::debug!(%error, run_id, "usage diagnostic could not be appended to the run");
        }
    }
}

#[async_trait]
impl UsageSink for StoreUsageSink {
    async fn record(&self, rec: ProviderUsage) {
        // Cost is only a number when the provider reported one or a catalog
        // estimate exists. `cost_usd() == None` means "unknown", never zero.
        let cost_usd = rec.usage.cost_usd();
        let cost_known = cost_usd.is_some();
        let cost_is_estimated =
            rec.usage.reported_cost_usd.is_none() && rec.usage.estimated_cost_usd.is_some();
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
            // AL-06: an unpriced observation stays `None` (JSON null) with an
            // explicit marker. Coercing it to `Some(0)` would claim a measured
            // free call when no price was ever known.
            cost_micros: cost_usd.map(|usd| (usd * 1_000_000.0).round().max(0.0) as i64),
            cost_unknown: !cost_known,
            latency_ms: rec.latency_ms as i64,
            ok: rec.ok,
            error_kind: rec.error_kind,
        };
        let (usage, owner): (Arc<dyn UsageRepository>, Option<String>) =
            if let Some(run_id) = record.run_id.as_deref() {
                match self
                    .ownership
                    .resource_owner(OwnedResource::Runs, run_id)
                    .await
                {
                    Ok(Some(owner)) if !owner.trim().is_empty() => {
                        (self.usage.scoped_to(&owner), Some(owner))
                    }
                    Ok(_) => {
                        tracing::error!(
                            run_id,
                            "provider usage has no owning run; accounting was not written"
                        );
                        return;
                    }
                    Err(error) => {
                        tracing::error!(run_id, %error, "could not resolve provider-usage owner");
                        return;
                    }
                }
            } else {
                (self.usage.clone(), None)
            };
        match usage.apply_provider_usage(&record, 1).await {
            Ok(()) => {
                if !cost_known {
                    // Cost is nullable now, but a row with no price still needs
                    // an explicit on-run disclosure so a zero cost is never
                    // mistaken for a measured one by downstream readers.
                    if let (Some(owner), Some(run_id)) =
                        (owner.as_deref(), record.run_id.as_deref())
                    {
                        self.append_diagnostic(
                            owner,
                            run_id,
                            "usage.cost_unknown",
                            "provider usage had no reported or estimated cost",
                            json!({"cost_known": false, "cost_is_estimated": false}),
                        )
                        .await;
                    }
                }
            }
            Err(error) => {
                // Failures are no longer logged and swallowed: they are
                // attached to the run so the turn cannot claim full success.
                tracing::error!(%error, "failed to persist provider usage");
                if let (Some(owner), Some(run_id)) = (owner.as_deref(), record.run_id.as_deref()) {
                    self.append_diagnostic(
                        owner,
                        run_id,
                        "usage.persist_failed",
                        "provider usage could not be persisted",
                        json!({"error": error.public_message(), "cost_is_estimated": cost_is_estimated}),
                    )
                    .await;
                }
            }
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
        assert!(totals.cost_unknown, "the unpriced observation must be disclosed");

        let records = store
            .list_usage_records(Some(run.to_string()), 10)
            .await
            .unwrap();
        assert_eq!(records.len(), 2);
        assert!(records.iter().any(|record| record.cached == Some(100)));
        let unpriced = records
            .iter()
            .find(|record| !record.ok)
            .expect("the failed, unpriced observation");
        assert!(unpriced.cost_unknown);
        assert_eq!(unpriced.cost_micros, None);
    }

    #[tokio::test]
    async fn unpriced_usage_is_disclosed_as_unknown_instead_of_a_measured_zero() {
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

        let sink = StoreUsageSink::new(store.clone());
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            latency_ms: 1,
            ok: true,
            error_kind: None,
            usage: Usage::default(),
        })
        .await;

        let events = store
            .repositories()
            .runs
            .list_events_after(run, 0, 100)
            .await
            .unwrap();
        let diagnostic = events
            .iter()
            .find(|event| event.kind == "usage.cost_unknown")
            .expect("an unpriced observation must be disclosed on the run");
        let payload: serde_json::Value = serde_json::from_str(&diagnostic.payload).unwrap();
        assert_eq!(payload["cost_known"], false);
        assert_eq!(payload["cost_is_estimated"], false);

        let records = store
            .list_usage_records(Some(run.to_string()), 10)
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert!(records[0].cost_unknown, "an unpriced model must stay unknown");
        assert_eq!(records[0].cost_micros, None, "never persist a fabricated zero");
    }
}
