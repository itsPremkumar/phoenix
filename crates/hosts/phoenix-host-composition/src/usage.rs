use async_trait::async_trait;
use phoenix_core::{EventId, PhoenixError, Severity};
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

    /// Disclosure is part of accounting, not a side effect: if the run cannot
    /// be told that accounting failed, the caller must see that failure too
    /// instead of a swallowed `tracing::debug!`.
    async fn append_diagnostic(
        &self,
        owner: &str,
        run_id: &str,
        kind: &str,
        message: &str,
        detail: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        let Some(runs) = self.runs.as_ref() else {
            // Repositories injected without a run repository have no run to
            // disclose on; the returned accounting error still surfaces.
            return Ok(());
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
        runs.scoped_to(owner)
            .append_event(&event)
            .await
            .map(|_| ())
            .map_err(|error| {
                tracing::error!(%error, run_id, kind, "usage diagnostic could not be appended to the run");
                PhoenixError::Storage(format!(
                    "usage diagnostic `{kind}` could not be appended to run {run_id}: {}",
                    error.public_message()
                ))
            })
    }

    /// Fallible accounting entry point. Callers reporting a successful turn
    /// must await this and treat `Err` as a failed turn. The `UsageSink`
    /// implementation below is a compatibility bridge for the still-void
    /// `phoenix_models::UsageSink::record` trait: it logs the error but cannot
    /// fail the turn until that trait and the router propagate it.
    pub async fn record(&self, rec: ProviderUsage) -> phoenix_core::Result<()> {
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
                        return Err(PhoenixError::Storage(format!(
                            "provider usage for run {run_id} has no owning run; accounting was not written"
                        )));
                    }
                    Err(error) => {
                        tracing::error!(run_id, %error, "could not resolve provider-usage owner");
                        return Err(PhoenixError::Storage(format!(
                            "could not resolve provider-usage owner for run {run_id}: {}",
                            error.public_message()
                        )));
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
                        .await?;
                    }
                }
                Ok(())
            }
            Err(error) => {
                tracing::error!(%error, "failed to persist provider usage");
                let mut disclosure_error = None;
                if let (Some(owner), Some(run_id)) = (owner.as_deref(), record.run_id.as_deref()) {
                    if let Err(disclosure) = self
                        .append_diagnostic(
                            owner,
                            run_id,
                            "usage.persist_failed",
                            "provider usage could not be persisted",
                            json!({"error": error.public_message(), "cost_is_estimated": cost_is_estimated}),
                        )
                        .await
                    {
                        tracing::error!(%disclosure, run_id, "the accounting failure could not be disclosed on the run");
                        disclosure_error = Some(disclosure);
                    }
                }
                // The persistence failure is always returned; a failed
                // compensating disclosure is reported alongside it, never
                // swallowed.
                Err(PhoenixError::Storage(match disclosure_error {
                    Some(disclosure) => format!(
                        "provider usage could not be persisted ({}); run disclosure also failed ({})",
                        error.public_message(),
                        disclosure.public_message()
                    ),
                    None => format!(
                        "provider usage could not be persisted: {}",
                        error.public_message()
                    ),
                }))
            }
        }
    }
}

#[async_trait]
impl UsageSink for StoreUsageSink {
    async fn record(&self, rec: ProviderUsage) -> phoenix_core::Result<()> {
        StoreUsageSink::record(self, rec).await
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
        .await
        .expect("the priced observation must be recorded");
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            latency_ms: 5,
            ok: false,
            error_kind: Some("unavailable".into()),
            usage: Usage::default(),
        })
        .await
        .expect("the unpriced observation must be recorded");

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
        .await
        .expect("the unpriced observation must be recorded");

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

    /// A repository that fails only the write, while every read still works,
    /// so the test can observe both the returned error and the compensating
    /// disclosure on the run.
    struct FailingUsage {
        inner: Arc<dyn UsageRepository>,
    }

    #[async_trait]
    impl UsageRepository for FailingUsage {
        fn scoped_to(&self, owner_id: &str) -> Arc<dyn UsageRepository> {
            Arc::new(Self {
                inner: self.inner.scoped_to(owner_id),
            })
        }

        async fn apply_provider_usage(
            &self,
            _record: &UsageRecord,
            _steps: u64,
        ) -> phoenix_core::Result<()> {
            Err(PhoenixError::Storage("injected write failure".into()))
        }

        async fn list_usage_records(
            &self,
            run_id: Option<String>,
            limit: usize,
        ) -> phoenix_core::Result<Vec<UsageRecord>> {
            self.inner.list_usage_records(run_id, limit).await
        }

        async fn usage_totals(
            &self,
            run_id: Option<String>,
        ) -> phoenix_core::Result<
            phoenix_storage_surrealdb::contracts::core_records::UsageTotals,
        > {
            self.inner.usage_totals(run_id).await
        }

        async fn dashboard(
            &self,
            since: Option<chrono::DateTime<chrono::Utc>>,
            session_limit: usize,
        ) -> phoenix_core::Result<
            phoenix_storage_surrealdb::contracts::usage_repository::UsageDashboardData,
        > {
            self.inner.dashboard(since, session_limit).await
        }
    }

    #[tokio::test]
    async fn a_failed_usage_write_is_returned_instead_of_swallowed() {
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

        let failing = Arc::new(FailingUsage {
            inner: repositories.usage,
        });
        let runs = store.repositories().runs.clone();
        let sink = StoreUsageSink::with_repositories_and_runs(
            failing,
            repositories.ownership,
            runs.clone(),
        );
        let error = sink
            .record(ProviderUsage {
                provider: "openai".into(),
                model: "gpt-4o".into(),
                run_id: Some(run.to_string()),
                latency_ms: 7,
                ok: true,
                error_kind: None,
                usage: Usage::default(),
            })
            .await
            .expect_err("a failed write must surface to the caller");
        assert!(
            error.to_string().contains("could not be persisted"),
            "{error}"
        );

        let events = runs
            .list_events_after(run, 0, 100)
            .await
            .unwrap();
        assert!(
            events
                .iter()
                .any(|event| event.kind == "usage.persist_failed"),
            "the compensating disclosure must still be attempted"
        );
    }

    #[tokio::test]
    async fn usage_without_an_owning_run_is_reported_as_an_accounting_failure() {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_in_memory("installation")
                .await
                .unwrap();
        let sink = StoreUsageSink::with_repositories(repositories.usage, repositories.ownership);
        let error = sink
            .record(ProviderUsage {
                provider: "openai".into(),
                model: "gpt-4o".into(),
                run_id: Some("run-with-no-owner".into()),
                latency_ms: 1,
                ok: true,
                error_kind: None,
                usage: Usage::default(),
            })
            .await
            .expect_err("a row with no owning run must not be silently dropped");
        assert!(error.to_string().contains("no owning run"), "{error}");
    }
}
