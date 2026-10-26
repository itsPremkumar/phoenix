//! `phoenix serve` — the local HTTP server (default command).

use std::sync::Arc;
use std::time::Duration;
use std::{future::IntoFuture, net::ToSocketAddrs, path::PathBuf};

use crate::setup;
use crate::usage;
use futures_util::FutureExt;
use phoenix_config::{Config, DatabaseEngine};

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
    // The engine decides where every durable seam persists. On SurrealDB the
    // owner-scoped adapters share one opened engine and the SQLite file stays
    // only as the embedded facade the router and the runner require; on SQLite
    // the compatibility store serves every seam itself.
    let repos = match config.database.engine {
        DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_phoenix_database(&config.database)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            EngineRepos::Surreal(Arc::new(repositories))
        }
        DatabaseEngine::Sqlite => EngineRepos::Sqlite(Arc::new(store.clone())),
    };
    let memory_repository: Arc<dyn phoenix_storage::MemoryRepository> = repos.memory();
    let task_repository: Arc<dyn phoenix_storage::TaskRepository> = repos.tasks();
    let run_repository: Arc<dyn phoenix_storage::RunRepository> = repos.runs();
    let tool_ledger_repository: Arc<dyn phoenix_storage::ToolLedgerRepository> =
        repos.tool_ledger();
    let usage_repository: Arc<dyn phoenix_storage::UsageRepository> = repos.usage();
    let audit_repository: Arc<dyn phoenix_storage::AuditReadRepository> = repos.audit();
    let expired_memories = memory_repository.prune_expired_memories().await?;
    if expired_memories > 0 {
        tracing::info!(count = expired_memories, "removed expired local memories");
    }
    // Reconcile work owned by a previous process before accepting new requests.
    // A tool invocation that was still pending when the process stopped may already have taken
    // effect outside the process, so it is marked indeterminate instead of being replayed.
    let interrupted_tools = tool_ledger_repository
        .mark_pending_tool_invocations_indeterminate()
        .await?;
    if interrupted_tools > 0 {
        tracing::warn!(
            count = interrupted_tools,
            "tool invocations interrupted by an earlier process stop are indeterminate"
        );
    }
    let recovery = run_repository.recover_in_flight_runs().await?;
    if recovery.total() > 0 {
        tracing::warn!(
            failed = recovery.failed,
            cancelled = recovery.cancelled,
            resumable = recovery.resumable,
            "reconciled runs interrupted by an earlier process stop"
        );
    }
    // Lease recovery must use the selected durable task backend. The supervisor's
    // legacy periodic pass is SQLite-backed; keep SurrealDB leases recoverable
    // through the same repository that claims and settles those tasks.
    let recovered_task_leases = task_repository.recover_expired_task_leases().await?;
    if recovered_task_leases > 0 {
        tracing::warn!(
            count = recovered_task_leases,
            "reclaimed expired task leases at startup"
        );
    }
    let listener = tokio::net::TcpListener::bind(&address).await?;
    // The model router reports one usage observation per provider request; the sink folds each
    // into durable run accounting.
    let usage_sink = Arc::new(usage::StoreUsageSink::with_repository(
        usage_repository.clone(),
    ));
    // The provider capture is opt-in and always redacted.
    let capture = phoenix_models::build_capture(&config);
    let models = match capture.as_ref() {
        Some((sink, redactor)) => phoenix_models::ModelRouter::build_with_capture(
            &config,
            Some(usage_sink),
            None,
            Some((sink.clone(), redactor.clone())),
        )?,
        None => phoenix_models::build_router(&config, Some(usage_sink), None)?,
    };
    let capture_sink = capture.as_ref().map(|(sink, _)| sink.clone());
    // The durable agent harness (phoenix.durable): opt-in via [plugins."phoenix.durable"].
    // SurrealDB is its only persistent backend (ADR-012); settings come from the
    // plugin's TOML settings and the model client adapts the router built above.
    let mut durable_plugins: Vec<Arc<dyn phoenix_plugins::PhoenixPlugin>> = Vec::new();
    let durable_plugin = if config
        .plugins
        .get("phoenix.durable")
        .map(|activation| activation.enabled)
        .unwrap_or(false)
    {
        let settings_value = config
            .plugins
            .get("phoenix.durable")
            .map(|activation| activation.settings.clone())
            .unwrap_or_default();
        match phoenix_durable_plugin::DurablePluginSettings::from_value(&settings_value) {
            Ok(settings) => {
                let model_client: Arc<dyn phoenix_durable_agent::model::ModelClient> = Arc::new(
                    phoenix_durable_agent::model::PhoenixModelsClient::new(Arc::new(models.clone())),
                );
                let plugin = Arc::new(phoenix_durable_plugin::DurablePlugin::new(
                    settings,
                    Some(model_client),
                ));
                durable_plugins.push(plugin.clone());
                Some(plugin)
            }
            Err(error) => {
                tracing::warn!(%error, "phoenix.durable settings invalid; the durable harness stays off");
                None
            }
        }
    } else {
        None
    };
    let (tools, mut plugin_host, plugin_statuses) =
        setup::build_tooling_with(&config, store.clone(), /*ignore_rules*/ false, durable_plugins)
            .await
            .map_err(|error| error.to_string())?;
    // The plugin mounted (and therefore activated) above; re-acquire the
    // harness handle for the API surface and the supervised host loop.
    let durable_harness = match &durable_plugin {
        Some(plugin) => match plugin.try_harness().await {
            Ok(harness) => Some(harness),
            Err(error) => {
                tracing::warn!(%error, "the durable harness did not activate");
                None
            }
        },
        None => None,
    };
    let tools = tools.with_session_repositories(repos.cross_session(), repos.conversations());
    let tools = match repos.artifacts() {
        Some(repository) => tools.with_artifact_repository(repository),
        None => tools,
    };
    let tools = match repos.file_intents() {
        Some(repository) => tools.with_file_intent_repository(repository),
        None => tools,
    };
    let tools = match repos.session_search() {
        Some(search) => tools.with_session_search_repository(search),
        None => tools,
    };
    // The stateful-agent layer is opt-in. When it is off, the routes that need it
    // answer "unavailable" and the agent is not offered the memory tools.
    let letta = match phoenix_letta::service_from_config(&config).await {
        Ok(service) => service,
        Err(error) => {
            tracing::warn!(%error, "the stateful-agent layer could not be opened; it stays unavailable");
            None
        }
    };
    if let Some(service) = letta.as_ref() {
        tracing::info!(root = %service.memory_root().display(), "the stateful-agent layer is on");
    }
    // The graph engine is opt-in. On SurrealDB it reuses the primary engine's
    // open handle; on SQLite it opens its own datastore next to the database
    // file, so the graph still stores its data in SurrealDB per the storage rule.
    let graph = if config.graph.enabled {
        match build_graph_engine(&config, &repos).await {
            Ok(engine) => {
                tracing::info!("the graph engine is on");
                Some(engine)
            }
            Err(error) => {
                tracing::warn!(%error, "the graph engine could not be opened; it stays unavailable");
                None
            }
        }
    } else {
        None
    };
    tracing::info!(
        %address,
        database = %database.display(),
        engine = repos.engine_label(),
        "Phoenix local workspace listening"
    );
    let cancellation = tokio_util::sync::CancellationToken::new();
    let task_lease_recovery_worker = if config.database.engine == DatabaseEngine::Surreal {
        let repository = task_repository.clone();
        let shutdown = cancellation.clone();
        Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = interval.tick() => match repository.recover_expired_task_leases().await {
                        Ok(count) if count > 0 => tracing::warn!(count, "reclaimed expired task leases"),
                        Ok(_) => {},
                        Err(error) => tracing::error!(%error, "could not reclaim expired task leases"),
                    }
                }
            }
        }))
    } else {
        None
    };
    spawn_skill_curator(&config, cancellation.clone());
    spawn_memory_maintenance(&config, &memory_repository, cancellation.clone());
    spawn_memory_sentinel(&config, &memory_repository, cancellation.clone());
    if let Some(repository) = repos.proactive_candidate_repository() {
        spawn_proactive_signal_worker(repository, cancellation.clone());
    }
    tracing::info!("startup checkpoint 1: background workers spawned");
    // The scheduler and the HTTP API share one automation service, so a job the API runs is
    // recorded exactly like a job the scheduler runs.
    let automations = build_automation_service_with_repositories(
        &config,
        store.clone(),
        repos.automations(),
        memory_repository.clone(),
        repos.goals(),
        repos.runs(),
        repos.tasks(),
        repos.tool_ledger(),
        repos.audit(),
        models.clone(),
        tools.clone(),
    );
    tracing::info!("startup checkpoint 2: automation service built");
    let automation_worker = spawn_automation_scheduler(
        automations.clone(),
        config.automations.tick_seconds,
        cancellation.clone(),
    );
    tracing::info!("startup checkpoint 3: automation scheduler spawned");
    let subagent_worker = if config.orchestrator.enable_subagents {
        let mut scheduler = phoenix_orchestrator::TaskScheduler::with_repository(
            task_repository.clone(),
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
        )
        .with_memory_repository(memory_repository.clone())
        .with_conversation_repository(repos.conversations())
        .with_cross_session_repository(repos.cross_session())
        .with_bot_repository(repos.bots())
        .with_goal_repository(repos.goals())
        .with_run_repository(run_repository.clone())
        .with_routing_repository(repos.routing())
        .with_task_repository(task_repository.clone())
        .with_tool_ledger_repository(tool_ledger_repository.clone());
        let agent = match repos.scorecard() {
            Some(repository) => agent.with_scorecard_repository(repository),
            None => agent,
        };
        let agent = match letta.clone() {
            Some(service) => agent.with_letta(service),
            None => agent,
        };
        // The cognition superstructure shares the SurrealDB datastore the repos
        // selected; a failure to open leaves the scheduled agent without it.
        let agent = match phoenix_cognition::service_from_config(config, "local", "default").await {
            Ok(Some(service)) => agent.with_cognition(service),
            Ok(None) => agent,
            Err(error) => {
                tracing::warn!(%error, "the cognition layer could not be opened; it stays unavailable");
                agent
            }
        };
        let verifier = phoenix_orchestrator::acceptance::AcceptanceTaskVerifier::new(
            evidence_collector,
            if config.orchestrator.verification_recipes.is_empty() {
                "phoenix.no_evidence_configured"
            } else {
                "phoenix.configured_command_recipes"
            },
        )?;
        let executor =
            phoenix_orchestrator::AgentTaskExecutor::new(agent, Arc::new(verifier), store.clone())
                .with_task_repository(task_repository.clone())
                .with_swarm_repository(repos.swarms());
        let executor = match repos.artifacts() {
            Some(repository) => executor.with_artifact_repository(repository),
            None => executor,
        };
        let executor = Arc::new(executor.with_collaboration(collaboration));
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
    // The goal-driven autopilot: enrolled goals are reconnoitered, planned,
    // staffed and supervised without operator babysitting. Off by default; it
    // never widens tool or permission surfaces, and the fleet kill switch
    // freezes it exactly like it freezes task claims.
    let autopilot_engine = if config.autonomy.enabled {
        let autopilot_agent = phoenix_agent::AgentRunner::new(
            store.clone(),
            config.clone(),
            models.clone(),
            tools.clone(),
        )
        .with_memory_repository(memory_repository.clone())
        .with_conversation_repository(repos.conversations())
        .with_cross_session_repository(repos.cross_session())
        .with_bot_repository(repos.bots())
        .with_goal_repository(repos.goals())
        .with_run_repository(run_repository.clone())
        .with_routing_repository(repos.routing())
        .with_task_repository(task_repository.clone())
        .with_tool_ledger_repository(tool_ledger_repository.clone());
        let autopilot_agent = match repos.scorecard() {
            Some(repository) => autopilot_agent.with_scorecard_repository(repository),
            None => autopilot_agent,
        };
        let autopilot_agent = match letta.clone() {
            Some(service) => autopilot_agent.with_letta(service),
            None => autopilot_agent,
        };
        let engine = std::sync::Arc::new(phoenix_orchestrator::goal_engine::GoalEngine::new(
            phoenix_orchestrator::goal_engine::GoalEngineParams {
                config: config.clone(),
                store: store.clone(),
                tasks: task_repository.clone(),
                bots: repos.bots(),
                conversations: repos.conversations(),
                contracts: Some(std::sync::Arc::new(store.clone())),
                agent: autopilot_agent,
                tool_names: tools.specs().into_iter().map(|spec| spec.name).collect(),
                toolsets: tools.toolsets().names(),
            },
        ));
        engine.spawn(cancellation.clone());
        tracing::info!(
            mode = %config.autonomy.mode,
            tick_seconds = config.autonomy.tick_seconds,
            "the goal autopilot is running"
        );
        Some(engine)
    } else {
        None
    };
    let mut extras = phoenix_api::Extras {
        automations: Some(automations),
        capture: capture_sink,
        letta,
        durable: durable_harness
            .clone()
            .map(|harness| Arc::new(phoenix_durable_api::DurableState::new(harness))),
        ..Default::default()
    };
    repos.configure_extras(&mut extras);
    tracing::info!("startup checkpoint 5: extras configured");
    // Bind the JCode-inspired control-plane features into the runtime lifecycle
    // and start the supervisor that enforces background-run budgets and
    // reconciles interrupted runs. On the SQLite path every accessor returns
    // `None`, so the control plane (and its supervisor) are a safe no-op there.
    let control_plane = std::sync::Arc::new(
        phoenix_orchestrator::ControlPlane::new("local")
            .with_plan_evolution(repos.plan_evolution())
            .with_assessments(repos.assessments())
            .with_scopes(repos.scopes())
            .with_worktrees(repos.worktrees())
            .with_session_snapshots(repos.session_snapshots())
            .with_provider_diagnostics(repos.provider_diagnostics())
            .with_run_recovery(repos.run_recovery())
            .with_overnight_runs(repos.overnight_runs()),
    );
    control_plane
        .clone()
        .spawn_supervisor(Duration::from_secs(10), cancellation.clone());
    tracing::info!("startup checkpoint 5b: control plane supervisor spawned");
    tracing::info!("startup checkpoint 6: building router");
    let router = phoenix_api::router_with_extras(
        store.clone(),
        config,
        models,
        tools,
        plugin_statuses,
        extras,
    );
    tracing::info!("startup checkpoint 7: router built");
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(cancellation.clone().cancelled_owned())
        .into_future();
    tracing::info!("startup checkpoint 8: entering supervise");
    let server_result = phoenix_runtime::supervise(
        server,
        phoenix_runtime::shutdown_signal(),
        cancellation.clone(),
        Duration::from_secs(30),
    )
    .await;
    cancellation.cancel();
    if let Some(worker) = automation_worker {
        if let Err(error) = worker.await {
            tracing::error!(%error, "automation scheduler task panicked");
        }
    }
    if let Some(worker) = task_lease_recovery_worker {
        if let Err(error) = worker.await {
            tracing::error!(%error, "task lease recovery worker panicked");
        }
    }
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

/// Build an automation service while injecting both durable schedules and agent memory.
///
/// The executor still receives the host runtime store for the operations whose repositories
/// have not yet been ported; memory, scheduler and run writes use their explicit backends —
/// the ones the serve runtime selected, so an automation lands in the same database as the
/// rest of the installation.
#[allow(clippy::too_many_arguments)]
pub fn build_automation_service_with_repositories(
    config: &Config,
    store: phoenix_storage::Store,
    automation_repository: std::sync::Arc<dyn phoenix_storage::AutomationRepository>,
    memory_repository: std::sync::Arc<dyn phoenix_storage::MemoryRepository>,
    goal_repository: std::sync::Arc<dyn phoenix_storage::GoalRepository>,
    run_repository: std::sync::Arc<dyn phoenix_storage::RunRepository>,
    task_repository: std::sync::Arc<dyn phoenix_storage::TaskRepository>,
    tool_ledger_repository: std::sync::Arc<dyn phoenix_storage::ToolLedgerRepository>,
    audit_repository: std::sync::Arc<dyn phoenix_storage::AuditReadRepository>,
    models: phoenix_models::ModelRouter,
    tools: phoenix_tools::ToolRegistry,
) -> phoenix_automations::AutomationService {
    let agent =
        phoenix_agent::AgentRunner::new(store.clone(), config.clone(), models, tools.clone())
            .with_memory_repository(memory_repository)
            .with_goal_repository(goal_repository)
            .with_run_repository(run_repository)
            .with_task_repository(task_repository)
            .with_tool_ledger_repository(tool_ledger_repository)
            .with_audit_repository(audit_repository);
    let workspace = config
        .security
        .workspace_roots
        .first()
        .map(|root| root.display().to_string());
    let executor = std::sync::Arc::new(crate::automation_runtime::RuntimeExecutor::new(
        store.clone(),
        agent,
        tools,
        workspace,
    ));
    let endpoints = phoenix_automations::local_endpoints(config);
    if !endpoints.is_empty() {
        tracing::info!(
            count = endpoints.len(),
            "the scheduler checks the local provider endpoints before a run"
        );
    }
    phoenix_automations::AutomationService::new(automation_repository)
        .with_executor(executor)
        .with_preflight(endpoints)
}

/// Spawn a background worker that is restarted when it fails.
///
/// A worker that dies takes its job with it: the automation scheduler stops firing,
/// the memory stops being maintained, and nothing says so. The failure is loud in a
/// log that nobody reads, and the service looks perfectly healthy while it is missing
/// half of what it is for.
///
/// The wrapper restarts a failed worker after a short delay, and the delay grows, so
/// a worker that is broken by something outside Phoenix does not spin.
fn spawn_supervised<F>(
    name: &'static str,
    shutdown: tokio_util::sync::CancellationToken,
    mut worker: F,
) -> tokio::task::JoinHandle<()>
where
    F: FnMut() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + 'static,
{
    tokio::spawn(async move {
        let mut attempt: u32 = 0;
        loop {
            if shutdown.is_cancelled() {
                break;
            }
            let result = std::panic::AssertUnwindSafe(worker()).catch_unwind().await;
            attempt = attempt.saturating_add(1);
            if result.is_ok() {
                // The worker returned on its own. A worker that is supposed to run
                // until the service stops should not return, so this is a failure too.
                tracing::error!(
                    worker = name,
                    attempt,
                    "a background worker stopped and is being restarted"
                );
            } else {
                tracing::error!(
                    worker = name,
                    attempt,
                    "a background worker panicked and is being restarted"
                );
            }
            let delay = Duration::from_millis((250u64.saturating_mul(attempt as u64)).min(30_000));
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = tokio::time::sleep(delay) => {}
            }
        }
    })
}

/// Spawn the automation scheduler.
///
/// The scheduler wakes every few seconds, claims the jobs that are due, runs them and records
/// the outcome. A job that keeps failing is auto-disabled by the service, so the loop cannot
/// spin forever.
fn spawn_automation_scheduler(
    service: phoenix_automations::AutomationService,
    tick_seconds: u64,
    shutdown: tokio_util::sync::CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    let tick_seconds = tick_seconds.clamp(1, 3600);
    Some(spawn_supervised(
        "automation-scheduler",
        shutdown.clone(),
        move || {
            let service = service.clone();
            let shutdown = shutdown.clone();
            Box::pin(async move {
                let tick = Duration::from_secs(tick_seconds);
                let mut ticker = tokio::time::interval(tick);
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = ticker.tick() => {
                            match service.run_due(chrono::Utc::now()).await {
                                Ok(jobs) if !jobs.is_empty() => {
                                    tracing::info!(count = jobs.len(), "ran due automations");
                                }
                                Ok(_) => {}
                                Err(error) => tracing::warn!(%error, "the automation scheduler tick failed"),
                            }
                        }
                    }
                }
            })
        },
    ))
}

/// Spawn the memory maintenance pass.
///
/// The pass expires the records that outlived their window, merges the duplicates, distils the
/// strong episodes into facts, promotes the reinforced short-term records and detects the
/// contradictions. It is opt-in: consolidation is a write, and a write the operator did not ask
/// for is a write the operator did not want.
fn spawn_memory_maintenance(
    config: &Config,
    repository: &Arc<dyn phoenix_storage::MemoryRepository>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config
            .memory
            .consolidation_interval_hours
            .clamp(1, 24 * 365)
            * 3600,
    );
    let scope = config.memory.scope_name();
    let max_items_per_type = config.memory.max_items_per_type;
    let repository = repository.clone();
    spawn_supervised("memory-maintenance", shutdown.clone(), move || {
        let repository = repository.clone();
        let scope = scope.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        let memory = phoenix_memory::MemoryService::with_repository(repository.clone())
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
        })
    });
}

fn spawn_proactive_signal_worker(
    repository: Arc<dyn phoenix_storage::ProactiveCandidateRepository>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    spawn_supervised("proactive-signal-inbox", shutdown.clone(), move || {
        let repository = repository.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(2));
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        match repository.reconcile_candidates().await {
                            Ok(report) if report.expired > 0 || report.unsnoozed > 0 => tracing::info!(expired=report.expired, unsnoozed=report.unsnoozed, "reconciled proactive candidates"),
                            Ok(_) => {},
                            Err(error) => tracing::warn!(%error, "proactive candidate reconciliation failed"),
                        }
                        match repository.process_pending_signals(20).await {
                            Ok(0) => {},
                            Ok(count) => tracing::info!(count, "processed proactive signals"),
                            Err(error) => tracing::warn!(%error, "proactive signal inbox pass failed"),
                        }
                    }
                }
            }
        })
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
    repository: &Arc<dyn phoenix_storage::MemoryRepository>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config
            .memory
            .consolidation_interval_hours
            .clamp(1, 24 * 365)
            * 3600,
    );
    let scope = config.memory.scope_name();
    // The embedder is built here, before the task is spawned, because the task
    // outlives the borrow of the configuration.
    let embedder = phoenix_memory::embedder_for(config);
    let repository = repository.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    let memory = phoenix_memory::MemoryService::with_repository(repository.clone())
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
    spawn_supervised("skill-curator", shutdown.clone(), move || {
        let roots = roots.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.tick().await;
            loop {
                tokio::select! {_ = shutdown.cancelled()=>break,_ = ticker.tick()=>{
                    for root in &roots {
                        let library=phoenix_skills::SkillLibrary::new(root.clone(),None);
                        let result=tokio::task::spawn_blocking(move||library.archive_stale(chrono::Duration::days(stale_days as i64),chrono::Utc::now())).await;
                        match result {Ok(Ok(items)) if !items.is_empty()=>tracing::info!(root=%root.display(),count=items.len(),"curated stale agent-managed skills"),Ok(Ok(_))=>{},Ok(Err(error))=>tracing::warn!(%error,root=%root.display(),"skill curator pass failed"),Err(error)=>tracing::warn!(%error,"skill curator worker failed")}
                    }
                }}
            }
        })
    });
}

/// Which backing store serves each durable seam of the runtime.
///
/// SurrealDB is the primary engine: one opened engine binds every owner-scoped
/// adapter, so threads, transcripts, runs, tasks, goals, memory, approvals,
/// identity, usage, audit, automations and the scheduled jobs all persist in the
/// same database. The SQLite file stays as the embedded facade the HTTP router
/// and the agent runner require — with every seam overridden, nothing is written
/// to it. On the SQLite engine the compatibility store serves each seam itself,
/// exactly as it always has.
enum EngineRepos {
    Sqlite(Arc<phoenix_storage::Store>),
    Surreal(Arc<phoenix_storage_surrealdb::SurrealRepositories>),
}

impl EngineRepos {
    fn engine_label(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "sqlite",
            Self::Surreal(_) => "surreal",
        }
    }

    fn proactive_candidate_repository(
        &self,
    ) -> Option<Arc<dyn phoenix_storage::ProactiveCandidateRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.proactive_candidates.clone()),
        }
    }

    fn memory(&self) -> Arc<dyn phoenix_storage::MemoryRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.memory.clone(),
        }
    }

    fn conversations(&self) -> Arc<dyn phoenix_storage::ConversationRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.conversations.clone(),
        }
    }

    fn cross_session(&self) -> Arc<dyn phoenix_storage::CrossSessionRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.cross_session.clone(),
        }
    }

    /// The transcript-search backend, when the engine supplies one of its own.
    fn session_search(&self) -> Option<Arc<dyn phoenix_storage::SessionSearchRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.session_search.clone()),
        }
    }

    fn artifacts(&self) -> Option<Arc<dyn phoenix_storage::ArtifactRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.artifacts.clone()),
        }
    }

    fn file_intents(&self) -> Option<Arc<dyn phoenix_storage::FileIntentRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.file_intents.clone()),
        }
    }

    fn plan_evolution(&self) -> Option<Arc<dyn phoenix_storage::PlanEvolutionRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.plan_evolution.clone()),
        }
    }

    fn assessments(&self) -> Option<Arc<dyn phoenix_storage::AssessmentRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.assessments.clone()),
        }
    }

    fn scopes(&self) -> Option<Arc<dyn phoenix_storage::ScopeRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.scopes.clone()),
        }
    }

    fn worktrees(&self) -> Option<Arc<dyn phoenix_storage::WorktreeRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.worktrees.clone()),
        }
    }

    fn session_snapshots(&self) -> Option<Arc<dyn phoenix_storage::SessionSnapshotRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.session_snapshots.clone()),
        }
    }

    fn provider_diagnostics(&self) -> Option<Arc<dyn phoenix_storage::ProviderDiagnosticsRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.provider_diagnostics.clone()),
        }
    }

    fn run_recovery(&self) -> Option<Arc<dyn phoenix_storage::RunRecoveryRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.run_recovery.clone()),
        }
    }

    fn overnight_runs(&self) -> Option<Arc<dyn phoenix_storage::OvernightRunRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.overnight_runs.clone()),
        }
    }

    fn runs(&self) -> Arc<dyn phoenix_storage::RunRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.runs.clone(),
        }
    }

    fn bots(&self) -> Arc<dyn phoenix_storage::BotRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.bots.clone(),
        }
    }

    fn tasks(&self) -> Arc<dyn phoenix_storage::TaskRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.tasks.clone(),
        }
    }

    fn swarms(&self) -> Arc<dyn phoenix_storage::SwarmRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.swarms.clone(),
        }
    }

    fn routing(&self) -> Arc<dyn phoenix_storage::RoutingRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.routing.clone(),
        }
    }

    fn goals(&self) -> Arc<dyn phoenix_storage::GoalRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.goals.clone(),
        }
    }

    fn tool_ledger(&self) -> Arc<dyn phoenix_storage::ToolLedgerRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.tool_ledger.clone(),
        }
    }

    fn usage(&self) -> Arc<dyn phoenix_storage::UsageRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.usage.clone(),
        }
    }

    fn audit(&self) -> Arc<dyn phoenix_storage::AuditReadRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.audit.clone(),
        }
    }

    fn automations(&self) -> Arc<dyn phoenix_storage::AutomationRepository> {
        match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.automations.clone(),
        }
    }

    /// The turn scorecard store, when the engine supplies one.
    fn scorecard(&self) -> Option<Arc<dyn phoenix_storage::ScorecardRepository>> {
        match self {
            Self::Sqlite(_) => None,
            Self::Surreal(repos) => Some(repos.scorecards.clone()),
        }
    }

    /// Fill every durable repository seam on the API extras.
    ///
    /// The seams the SQLite compatibility path never carried a backend-neutral
    /// repository for stay unset there and keep falling back to the router's
    /// embedded store, exactly as before; on SurrealDB every one of them binds
    /// its owner-scoped adapter.
    fn configure_extras(&self, extras: &mut phoenix_api::Extras) {
        extras.memory_repository = Some(self.memory());
        extras.artifact_repository = self.artifacts();
        extras.file_intent_repository = self.file_intents();
        extras.cross_session_repository = Some(self.cross_session());
        extras.session_search_repository = self.session_search();
        extras.run_repository = Some(self.runs());
        extras.routing_repository = Some(self.routing());
        extras.bot_repository = Some(self.bots());
        extras.task_repository = Some(self.tasks());
        extras.swarm_repository = Some(match self {
            Self::Sqlite(store) => store.clone(),
            Self::Surreal(repos) => repos.swarms.clone(),
        });
        extras.goal_repository = Some(self.goals());
        extras.tool_ledger_repository = Some(self.tool_ledger());
        extras.usage_repository = Some(self.usage());
        extras.audit_repository = Some(self.audit());
        match self {
            Self::Sqlite(store) => {
                // The seams the compatibility path has no separate repository for
                // keep falling back to the router's embedded store.
                extras.agent_message_repository = Some(store.clone());
                extras.bot_config_repository = Some(store.clone());
                extras.managed_subagent_repository = Some(store.clone());
                extras.approval_repository = Some(store.clone());
                extras.scheduled_job_repository = Some(store.clone());
                extras.notification_repository = Some(store.clone());
                extras.operations_repository = Some(store.clone());
                extras.repair_repository = Some(store.clone());
                extras.estop_repository = Some(store.clone());
                extras.mod_repository = Some(store.clone());
                extras.skill_repository = Some(store.clone());
                extras.assistant_repository = Some(store.clone());
                extras.evolution_repository = Some(store.clone());
                extras.capability_repository = Some(store.clone());
                extras.learning_repository = Some(store.clone());
                extras.workflow_repository = Some(store.clone());
                extras.group_graph_repository = Some(store.clone());
                extras.health_repository = Some(store.clone());
            }
            Self::Surreal(repos) => {
                extras.conversation_repository = Some(repos.conversations.clone());
                extras.context_window_repository = Some(repos.context_windows.clone());
                extras.agent_message_repository = Some(repos.agent_messages.clone());
                extras.bot_config_repository = Some(repos.bot_config.clone());
                extras.managed_subagent_repository = Some(repos.managed_subagents.clone());
                extras.goal_contract_repository = Some(repos.goal_contracts.clone());
                extras.approval_repository = Some(repos.approvals.clone());
                extras.identity_repository = Some(repos.identity.clone());
                extras.ownership_repository = Some(repos.ownership.clone());
                extras.scheduled_job_repository = Some(repos.scheduled_jobs.clone());
                extras.cron_repository = Some(repos.cron.clone());
                extras.notification_repository = Some(repos.notifications.clone());
                extras.operations_repository = Some(repos.operations.clone());
                extras.repair_repository = Some(repos.repair.clone());
                extras.estop_repository = Some(repos.estops.clone());
                extras.mod_repository = Some(repos.mods.clone());
                extras.skill_repository = Some(repos.skills.clone());
                extras.assistant_repository = Some(repos.assistants.clone());
                extras.evolution_repository = Some(repos.evolution.clone());
                extras.capability_repository = Some(repos.capabilities.clone());
                extras.learning_repository = Some(repos.learning.clone());
                extras.workflow_repository = Some(repos.workflows.clone());
                extras.group_graph_repository = Some(repos.group_graph.clone());
                extras.project_repository = Some(repos.projects.clone());
                extras.proactive_candidate_repository = self.proactive_candidate_repository();
                extras.peer_repository = Some(repos.peers.clone());
                extras.health_repository = Some(repos.health.clone());
                extras.scorecard_repository = Some(repos.scorecards.clone());
                extras.plan_evolution_repository = self.plan_evolution();
                extras.assessment_repository = self.assessments();
                extras.scope_repository = self.scopes();
                extras.worktree_repository = self.worktrees();
                extras.session_snapshot_repository = self.session_snapshots();
                extras.provider_diagnostics_repository = self.provider_diagnostics();
                extras.run_recovery_repository = self.run_recovery();
                extras.overnight_run_repository = self.overnight_runs();
            }
        }
    }
}

/// Build the graph engine for the selected database engine.
///
/// On SurrealDB the engine reuses the primary datastore's open handle —
/// SurrealKV locks its directory to one process, and a second open would
/// fail. On SQLite it opens its own SurrealDB datastore next to the database
/// file, because the storage rule keeps the graph in SurrealDB regardless of
/// what serves the rest of the application.
async fn build_graph_engine(
    config: &Config,
    repos: &EngineRepos,
) -> Result<phoenix_graphrag::GraphEngine, String> {
    match repos {
        EngineRepos::Surreal(repositories) => phoenix_graphrag::GraphEngine::offline(
            phoenix_storage_surrealdb::SurrealGraphRepository::from_engine(
                repositories.engine.clone(),
            ),
        )
        .map_err(|error| error.to_string()),
        EngineRepos::Sqlite(_) => {
            let path = config.graph.path.clone().unwrap_or_else(|| {
                std::path::PathBuf::from(&config.database.url)
                    .with_extension("graph.surrealdb")
                    .display()
                    .to_string()
            });
            let surreal = phoenix_storage_surrealdb::SurrealConfig {
                endpoint: phoenix_storage_surrealdb::SurrealEndpoint::Local {
                    path: std::path::PathBuf::from(path),
                },
                ..phoenix_storage_surrealdb::SurrealConfig::default()
            };
            phoenix_graphrag::GraphEngine::open(&surreal)
                .await
                .map_err(|error| error.to_string())
        }
    }
}
