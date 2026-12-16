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
                        // The usage row is already persisted and this marker
                        // only sharpens the run's cost reading, so a failed
                        // append is logged rather than failing the whole run.
                        if let Err(error) = self
                            .append_diagnostic(
                                owner,
                                run_id,
                                "usage.cost_unknown",
                                "provider usage had no reported or estimated cost",
                                json!({"cost_known": false, "cost_is_estimated": false}),
                            )
                            .await
                        {
                            tracing::error!(
                                %error,
                                run_id,
                                "the unpriced-usage marker could not be disclosed on the run"
                            );
                        }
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

    #[tokio::test]
    async fn sink_persists_observations_and_folds_them_into_the_run() {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated("installation")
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
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated("installation")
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
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated("installation")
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
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated("installation")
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

    fn unsupported<T>() -> phoenix_core::Result<T> {
        Err(PhoenixError::Unavailable(
            "not used by the usage-diagnostic test".into(),
        ))
    }

    /// The accounting write succeeds, so the unpriced-usage marker is pure
    /// disclosure. Its append loses a transaction race exactly like the one in
    /// the D-11 server log.
    struct ConflictRuns;

    #[async_trait]
    impl RunRepository for ConflictRuns {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn RunRepository> {
            Arc::new(Self)
        }

        async fn recover_in_flight_runs(
            &self,
        ) -> phoenix_core::Result<phoenix_storage_surrealdb::RunRecoverySummary> {
            unsupported()
        }

        async fn create_run_with_parent(
            &self,
            _: RunId,
            _: ThreadId,
            _: &str,
            _: Option<RunId>,
        ) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn get_run(
            &self,
            _: RunId,
        ) -> phoenix_core::Result<Option<phoenix_storage_surrealdb::RunRow>> {
            unsupported()
        }

        async fn list_runs(
            &self,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RunRow>> {
            unsupported()
        }

        async fn list_runs_for_thread(
            &self,
            _: ThreadId,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RunRow>> {
            unsupported()
        }

        async fn list_active_runs(
            &self,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RunRow>> {
            unsupported()
        }

        async fn count_run_outcomes(&self) -> phoenix_core::Result<(i64, i64)> {
            unsupported()
        }

        async fn set_run_agent(&self, _: RunId, _: &str) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn set_run_model(&self, _: RunId, _: &str) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn classify_run_failure(&self, _: RunId, _: &str) -> phoenix_core::Result<bool> {
            unsupported()
        }

        async fn transition_state(
            &self,
            _: RunId,
            _: phoenix_core::RunState,
            _: Option<&str>,
        ) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn complete_run_with_output(&self, _: RunId, _: &str) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn request_run_cancellation(&self, _: RunId) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn append_event(&self, _: &EventRow) -> phoenix_core::Result<i64> {
            Err(PhoenixError::Storage(
                "the transaction failed: cannot commit: There was a problem with the \
                 key-value store: Transaction conflict: Transaction write conflict. \
                 This transaction can be retried"
                    .into(),
            ))
        }

        async fn list_events_after(
            &self,
            _: RunId,
            _: i64,
            _: usize,
        ) -> phoenix_core::Result<Vec<EventRow>> {
            unsupported()
        }

        async fn latest_event_seq(&self, _: RunId) -> phoenix_core::Result<i64> {
            unsupported()
        }

        async fn latest_event_kind(
            &self,
            _: RunId,
            _: &str,
        ) -> phoenix_core::Result<Option<EventRow>> {
            unsupported()
        }

        async fn is_resumable_root_chat(&self, _: RunId) -> phoenix_core::Result<bool> {
            unsupported()
        }

        async fn is_resumable_subagent(&self, _: RunId) -> phoenix_core::Result<bool> {
            unsupported()
        }

        async fn list_child_run_activity(
            &self,
            _: RunId,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::ChildRunActivity>> {
            unsupported()
        }

        async fn append_agent_progress(&self, _: RunId, _: &str) -> phoenix_core::Result<bool> {
            unsupported()
        }

        async fn create_recipe_run(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
            _: i64,
        ) -> phoenix_core::Result<()> {
            unsupported()
        }

        async fn get_recipe_run(
            &self,
            _: &str,
        ) -> phoenix_core::Result<Option<phoenix_storage_surrealdb::RecipeRunRow>> {
            unsupported()
        }

        async fn update_recipe_run(
            &self,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
            _: Option<&str>,
            _: Option<&str>,
            _: bool,
        ) -> phoenix_core::Result<bool> {
            unsupported()
        }

        async fn list_recipe_runs_for_thread(
            &self,
            _: &str,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RecipeRunRow>> {
            unsupported()
        }

        async fn list_resumable_recipe_runs(
            &self,
            _: usize,
        ) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::RecipeRunRow>> {
            unsupported()
        }
    }

    struct RecordingUsage {
        writes: Arc<std::sync::atomic::AtomicUsize>,
    }

    #[async_trait]
    impl UsageRepository for RecordingUsage {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn UsageRepository> {
            Arc::new(Self {
                writes: self.writes.clone(),
            })
        }

        async fn apply_provider_usage(
            &self,
            _record: &UsageRecord,
            _steps: u64,
        ) -> phoenix_core::Result<()> {
            self.writes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        async fn list_usage_records(
            &self,
            _run_id: Option<String>,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<UsageRecord>> {
            Ok(Vec::new())
        }

        async fn usage_totals(
            &self,
            _run_id: Option<String>,
        ) -> phoenix_core::Result<phoenix_storage_surrealdb::contracts::core_records::UsageTotals>
        {
            Ok(Default::default())
        }

        async fn dashboard(
            &self,
            _since: Option<chrono::DateTime<chrono::Utc>>,
            _session_limit: usize,
        ) -> phoenix_core::Result<
            phoenix_storage_surrealdb::contracts::usage_repository::UsageDashboardData,
        > {
            Ok(Default::default())
        }
    }

    struct OwnerLookup;

    #[async_trait]
    impl OwnershipRepository for OwnerLookup {
        async fn resource_owner(
            &self,
            _resource: OwnedResource,
            _id: &str,
        ) -> phoenix_core::Result<Option<String>> {
            Ok(Some("owner-1".into()))
        }

        async fn check_ownership(
            &self,
            _resource: OwnedResource,
            _id: &str,
            _principal: &phoenix_security::identity::Principal,
        ) -> phoenix_core::Result<phoenix_storage_surrealdb::Ownership> {
            unsupported()
        }

        async fn set_resource_owner(
            &self,
            _resource: OwnedResource,
            _id: &str,
            _owner: &str,
        ) -> phoenix_core::Result<bool> {
            unsupported()
        }

        async fn claim_legacy_rows(
            &self,
            _owner: phoenix_security::identity::UserId,
        ) -> phoenix_core::Result<Vec<(OwnedResource, usize)>> {
            unsupported()
        }

        async fn count_legacy_rows(&self) -> phoenix_core::Result<usize> {
            unsupported()
        }

        async fn list_owned_ids(
            &self,
            _resource: OwnedResource,
            _owner: &str,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<String>> {
            unsupported()
        }
    }

    #[tokio::test]
    async fn a_conflicting_usage_marker_does_not_fail_the_accounted_turn() {
        let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sink = StoreUsageSink::with_repositories_and_runs(
            Arc::new(RecordingUsage {
                writes: writes.clone(),
            }),
            Arc::new(OwnerLookup),
            Arc::new(ConflictRuns),
        );
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some("run-conflict".into()),
            latency_ms: 3,
            ok: true,
            error_kind: None,
            usage: Usage::default(),
        })
        .await
        .expect("a lost diagnostic race must not fail the accounted turn");
        assert_eq!(
            writes.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the usage row is still persisted"
        );
    }
}
