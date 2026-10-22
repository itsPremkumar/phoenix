//! `phoenix serve` — the local HTTP server (default command).

use std::sync::Arc;
use std::time::Duration;
use std::{future::IntoFuture, net::ToSocketAddrs, path::PathBuf};

use phoenix_config::Config;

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
    // Reconcile work owned by a previous process before accepting new requests.
    // A tool invocation that was still pending when the process stopped may already have taken
    // effect outside the process, so it is marked indeterminate instead of being replayed.
    let interrupted_tools = store.mark_pending_tool_invocations_indeterminate().await?;
    if interrupted_tools > 0 {
        tracing::warn!(
            count = interrupted_tools,
            "tool invocations interrupted by an earlier process stop are indeterminate"
        );
    }
    let recovery = store.recover_in_flight_runs().await?;
    if recovery.total() > 0 {
        tracing::warn!(
            failed = recovery.failed,
            cancelled = recovery.cancelled,
            resumable = recovery.resumable,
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
    let subagent_worker = if config.orchestrator.enable_subagents {
        let scheduler = phoenix_orchestrator::TaskScheduler::new(
            store.clone(),
            config.orchestrator.max_concurrency,
            Duration::from_secs(300),
        )?;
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
        let executor = Arc::new(phoenix_orchestrator::AgentTaskExecutor::new(
            agent,
            Arc::new(verifier),
            store.clone(),
        ));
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
