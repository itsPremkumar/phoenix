use std::sync::Arc;
use std::time::Duration;
use std::{future::IntoFuture, net::ToSocketAddrs, path::PathBuf};

mod usage;

/// Translate validated configuration into the built-in tool policy.
///
/// Discovery stays closed unless the operator asked for it: filesystem tools require a workspace
/// root, writes require `security.read_only = false`, and the shell requires both
/// `security.allow_shell = true` and a bounded `[tools] shell_allowlist`.
fn tool_policy_config(
    config: &phoenix_config::Config,
) -> Result<phoenix_tools::ToolPolicyConfig, String> {
    let max_auto_risk = match config.security.max_auto_risk.trim() {
        "" => None,
        value => Some(phoenix_core::RiskLevel::parse(value).ok_or_else(|| {
            format!("security.max_auto_risk `{value}` is not a valid risk level")
        })?),
    };
    Ok(phoenix_tools::ToolPolicyConfig {
        roots: config.security.workspace_roots.clone(),
        read_only: config.security.read_only,
        denied_tools: config.security.denied_tools.clone(),
        allow_shell: config.security.allow_shell,
        process_sandbox: config.security.process_sandbox,
        shell_allowlist: config.tools.shell_allowlist.clone(),
        default_timeout_ms: config.tools.default_timeout_ms,
        default_max_output_bytes: config.tools.default_max_output_bytes,
        max_auto_risk,
    })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "phoenix=info,tower_http=info".into()),
        )
        .init();

    let config = phoenix_config::Config::load()?;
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
    let tool_policy = tool_policy_config(&config)?;
    let filesystem_plugin_id = phoenix_tools::FilesystemPlugin::ID;
    let mut plugin_config = config.plugins.clone();
    let mut linked_plugins: Vec<Arc<dyn phoenix_plugins::PhoenixPlugin>> = Vec::new();
    if !config.security.workspace_roots.is_empty()
        || plugin_config.contains_key(filesystem_plugin_id)
    {
        linked_plugins.push(Arc::new(phoenix_tools::FilesystemPlugin::with_policy(
            &tool_policy,
        )?));
        // Workspace roots have historically enabled read-only filesystem tools. Preserve that
        // local behavior while keeping the grant narrowly scoped to registering linked tools.
        plugin_config
            .entry(filesystem_plugin_id.into())
            .or_insert_with(|| {
                let mut activation = phoenix_plugins::PluginActivation::default();
                activation.grants.insert("tools.register".into());
                activation
            });
    }
    let mut plugin_host = phoenix_plugins::PluginHost::new();
    plugin_host.mount(linked_plugins, &plugin_config).await?;
    let mut tools = phoenix_tools::ToolRegistry::plugin_host(&tool_policy)?;
    for tool in plugin_host.tools() {
        tools.register_plugin_tool(tool)?;
    }
    // Agent-to-agent messaging is part of the built-in workforce surface; it is policy-gated like
    // every other tool and hidden when mutated by the deny list.
    tools.register_plugin_tool(std::sync::Arc::new(
        phoenix_tools::WorkforceMessagingTool::new(store.clone()),
    ))?;
    let plugin_statuses = plugin_host.statuses().to_vec();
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
