//! `phoenix serve` — the local HTTP server (default command).

use std::sync::Arc;
use std::time::Duration;
use std::{future::IntoFuture, net::ToSocketAddrs, path::PathBuf};

use phoenix_config::Config;
use phoenix_storage::Store;

use crate::setup;
use crate::usage;

pub async fn run(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    let address = format!("{}:{}", config.server.bind, config.server.port);
    let resolved = address.to_socket_addrs()?.collect::<Vec<_>>();
    if resolved.is_empty() || resolved.iter().any(|socket| !socket.ip().is_loopback()) {
        return Err(format!(
            "Phoenix is not yet authenticated for network access; bind to loopback, not {address}"
        )
        .into());
    }
    if config
        .server
        .api_token
        .as_ref()
        .is_some_and(|token| token.is_empty())
    {
        return Err("server.api_token must not be empty; remove it to disable authentication or provide a non-empty secret".into());
    }
    let database = PathBuf::from(&config.database.url);
    if let Some(parent) = database.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let store = phoenix_storage::Store::new(&database)?;
    let expired_memories = store.prune_expired_memories().await?;
    if expired_memories > 0 {
        tracing::info!(count = expired_memories, "removed expired local memories");
    }
    // Runs only progress inside the process that created them. Any run left in flight by a
    // previous process is finalized here so `GET /api/runs` never reports ghost work.
    let recovery = store.recover_in_flight_runs().await?;
    if recovery.total() > 0 {
        tracing::warn!(
            failed = recovery.failed,
            cancelled = recovery.cancelled,
            "reconciled runs interrupted by an earlier process stop"
        );
    }
    let listener = tokio::net::TcpListener::bind(&address).await?;
    // The model router reports one usage observation per provider request; the sink folds each
    // into durable run accounting.
    let usage_sink = Arc::new(usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(&config, Some(usage_sink), None)?;
    let (tools, mut plugin_host, plugin_statuses) =
        setup::build_tooling(&config, store.clone(), /*ignore_rules*/ false)
            .await
            .map_err(|error| error.to_string())?;
    tracing::info!(%address, database = %database.display(), "Phoenix local workspace listening");
    let cancellation = tokio_util::sync::CancellationToken::new();
    spawn_skill_curator(&config, cancellation.clone());
    spawn_memory_maintenance(&config, &store, cancellation.clone());
    spawn_memory_sentinel(&config, &store, cancellation.clone());
    let subagent_worker = if config.orchestrator.enable_subagents {
        let mut scheduler = phoenix_orchestrator::TaskScheduler::new(
            store.clone(),
            config.orchestrator.max_concurrency,
            Duration::from_secs(300),
        )?;
        // The collaboration mode decides how a task is worked on.
        let collaboration =
            phoenix_orchestrator::CollaborationMode::parse(&config.orchestrator.collaboration)
                .map_err(|error| error.to_string())?;
        scheduler = scheduler.with_collaboration(collaboration);
        tracing::info!(mode = collaboration.as_str(), "collaboration mode");
        // A guardian review must approve a task's result before the task completes. The
        // reviewer is fail-closed: an unreachable or unparseable answer parks the task.
        if config.orchestrator.guardian {
            let reviewer_models = models.clone();
            let reviewer = std::sync::Arc::new(phoenix_orchestrator::guardian::ModelReviewer::new(
                move |prompt: String| {
                    let models = reviewer_models.clone();
                    async move {
                        let model = models.default_model().ok_or_else(|| {
                            phoenix_core::PhoenixError::Config(
                                "the guardian reviewer needs a default model".into(),
                            )
                        })?;
                        let request = phoenix_models::ChatRequest::new(
                            model,
                            vec![phoenix_core::Message::user(prompt)],
                        );
                        let response = models.complete(&request).await?;
                        Ok(response.content)
                    }
                },
            ));
            scheduler = scheduler.with_guardian(reviewer);
            tracing::info!("guardian review is enabled for scheduled tasks");
        }
        let agent = phoenix_agent::AgentRunner::new(
            store.clone(),
            config.clone(),
            models.clone(),
            tools.clone(),
        );
        let verifier = phoenix_orchestrator::acceptance::AcceptanceTaskVerifier::new(
            Arc::new(phoenix_orchestrator::acceptance::NoEvidenceCollector),
            "phoenix.no_evidence_configured",
        )?;
        let executor = Arc::new(
            phoenix_orchestrator::AgentTaskExecutor::new(agent, Arc::new(verifier), store.clone())
                .with_collaboration(collaboration),
        );
        let worker_shutdown = cancellation.clone();
        let concurrency = config.orchestrator.max_concurrency;
        Some(tokio::spawn(async move {
            scheduler
                .run_worker(
                    "phoenix-local-subagents",
                    Duration::from_millis(250),
                    worker_shutdown,
                    executor,
                )
                .await
                .map(|summary| (summary, concurrency))
        }))
    } else {
        None
    };
    let server = axum::serve(
        listener,
        phoenix_api::router_with_plugin_status(store, config, models, tools, plugin_statuses),
    )
    .with_graceful_shutdown(cancellation.clone().cancelled_owned())
    .into_future();
    let server_result = phoenix_runtime::supervise(
        server,
        phoenix_runtime::shutdown_signal(),
        cancellation.clone(),
        Duration::from_secs(30),
    )
    .await;
    cancellation.cancel();
    if let Some(worker) = subagent_worker {
        match worker.await {
            Ok(Ok((summary, concurrency))) => {
                tracing::info!(?summary, concurrency, "subagent worker stopped")
            }
            Ok(Err(error)) => tracing::error!(%error, "subagent worker stopped with an error"),
            Err(error) => tracing::error!(%error, "subagent worker task panicked"),
        }
    }
    let plugin_shutdown = plugin_host.shutdown().await;
    server_result??;
    plugin_shutdown?;
    Ok(())
}

/// Spawn the memory maintenance pass.
///
/// The pass expires the records that outlived their window, merges the duplicates,
/// distils the strong episodes into facts, promotes the reinforced short-term records
/// and detects the contradictions. It is opt-in: consolidation is a write, and a
/// write the operator did not ask for is a write the operator did not want.
fn spawn_memory_maintenance(
    config: &Config,
    store: &Store,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config.memory.consolidation_interval_hours.clamp(1, 24 * 365) * 3600,
    );
    let scope = config.memory.scope_name();
    let max_items_per_type = config.memory.max_items_per_type;
    let store = store.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    let memory = phoenix_memory::MemoryService::new(std::sync::Arc::new(store.clone()))
                        .with_retention_days(0);
                    let consolidation = phoenix_memory::ConsolidationService::new(memory)
                        .with_policy(phoenix_memory::ConsolidationPolicy {
                            max_items_per_type,
                            ..phoenix_memory::ConsolidationPolicy::default()
                        });
                    match consolidation.consolidate(&scope).await {
                        Ok(report) => tracing::info!(
                            scope=%scope,
                            expired=report.expired,
                            deduplicated=report.deduplicated,
                            promoted=report.promoted.len(),
                            conflicts=report.conflicts.len(),
                            trimmed=report.trimmed,
                            "memory maintenance pass finished"
                        ),
                        Err(error) => tracing::warn!(%error, scope=%scope, "memory maintenance pass failed"),
                    }
                }
            }
        }
    });
}

/// Spawn the memory sentinel.
///
/// The sentinel is the memory subsystem repairing itself: it rebuilds the
/// full-text index where it has drifted, re-embeds the records whose vector came
/// from a model that is no longer configured, expires the records that outlived
/// their window, clears the working-memory slots that were never cleared, and
/// retires the experiences that stopped working.
///
/// It never removes a live record and never invents one. Every write it makes is
/// either a rebuild of something derived from the records or a mark of something
/// that has expired.
fn spawn_memory_sentinel(
    config: &Config,
    store: &Store,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config.memory.consolidation_interval_hours.clamp(1, 24 * 365) * 3600,
    );
    let scope = config.memory.scope_name();
    // The embedder is built here, before the task is spawned, because the task
    // outlives the borrow of the configuration.
    let embedder = phoenix_memory::embedder_for(config);
    let store = store.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    let memory = phoenix_memory::MemoryService::new(std::sync::Arc::new(store.clone()))
                        .with_retention_days(0)
                        .with_embedder(embedder.clone());
                    let sentinel = phoenix_memory::Sentinel::new(memory);
                    match sentinel.repair(&scope).await {
                        Ok(report) if !report.is_clean() => {
                            tracing::info!(scope=%scope, "{}", report.summary());
                        }
                        Ok(_) => {}
                        Err(error) => {
                            tracing::warn!(%error, scope=%scope, "the memory sentinel pass failed");
                        }
                    }
                }
            }
        }
    });
}

fn spawn_skill_curator(config: &Config, shutdown: tokio_util::sync::CancellationToken) {
    if !config.learning.curator_enabled {
        return;
    }
    let interval = Duration::from_secs(config.learning.curator_interval_hours.clamp(1, 720) * 3600);
    let stale_days = config.learning.curator_stale_after_days.clamp(1, 3650);
    let mut roots = phoenix_skills::default_skill_dirs(None)
        .into_iter()
        .take(1)
        .collect::<Vec<_>>();
    roots.extend(
        config
            .security
            .workspace_roots
            .iter()
            .map(|root| root.join(".phoenix").join("skills")),
    );
    roots.sort();
    roots.dedup();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.tick().await;
        loop {
            tokio::select! {_ = shutdown.cancelled()=>break,_=ticker.tick()=>{
                for root in &roots {
                    let library=phoenix_skills::SkillLibrary::new(root.clone(),None);
                    let result=tokio::task::spawn_blocking(move||library.archive_stale(chrono::Duration::days(stale_days as i64),chrono::Utc::now())).await;
                    match result {Ok(Ok(items)) if !items.is_empty()=>tracing::info!(root=%root.display(),count=items.len(),"curated stale agent-managed skills"),Ok(Ok(_))=>{},Ok(Err(error))=>tracing::warn!(%error,root=%root.display(),"skill curator pass failed"),Err(error)=>tracing::warn!(%error,"skill curator worker failed")}
                }
            }}
        }
    });
}
