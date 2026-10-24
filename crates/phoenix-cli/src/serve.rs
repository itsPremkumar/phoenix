//! `phoenix serve` — the local HTTP server (default command).

use std::sync::Arc;
use std::time::Duration;
use std::{future::IntoFuture, net::ToSocketAddrs, path::PathBuf};

use futures_util::FutureExt;
use phoenix_config::{Config, DatabaseEngine};
use crate::setup;
use crate::usage;

pub async fn run(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    // `database.engine = "surreal"` selects the SurrealDB primary runtime: the agent
    // loop's durable state — threads, transcripts, runs, tasks, goals, memory,
    // approvals, identity, usage, audit, automations and scheduled jobs — is stored
    // through the SurrealDB repositories injected into the API's backend-neutral
    // seams. The SQLite compatibility store stays open underneath for the surfaces
    // whose repositories have not been ported yet (workforce, sessions, routing
    // decisions, projects), so those routes keep working unchanged.
    //
    // Owner-aware SurrealDB adapters are bound to the single-operator owner here;
    // request paths re-scope them per principal through `scoped_to`.
    let surreal = match config.database.engine {
        DatabaseEngine::Surreal => {
            let settings = phoenix_storage_surrealdb::SurrealConfig::from_phoenix_database(
                &config.database,
            )?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&settings, "local-user")
                    .await?;
            tracing::info!(
                endpoint = %settings.endpoint.as_url(),
                namespace = %settings.namespace,
                database = %settings.database,
                "the SurrealDB primary engine is on"
            );
            Some(repositories)
        }
        DatabaseEngine::Sqlite => None,
    };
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
    // Every repository below is a backend-neutral seam: the SurrealDB runtime
    // supplies its adapters, and the SQLite compatibility path supplies the store.
    // A repository whose SurrealDB adapter does not exist yet stays on SQLite.
    let memory_repository: Arc<dyn phoenix_storage::MemoryRepository> = match surreal.as_ref() {
        Some(repositories) => repositories.memory.clone(),
        None => Arc::new(store.clone()),
    };
    // The scheduler and the task HTTP surface use the backend-neutral contract; the
    // goal endpoints ride the same seam because `TaskRepository` carries goals.
    let task_repository: Arc<dyn phoenix_storage::TaskRepository> = match surreal.as_ref() {
        Some(repositories) => repositories.tasks.clone(),
        None => Arc::new(store.clone()),
    };
    let run_repository: Arc<dyn phoenix_storage::RunRepository> = match surreal.as_ref() {
        Some(repositories) => repositories.runs.clone(),
        None => Arc::new(store.clone()),
    };
    let tool_ledger_repository: Arc<dyn phoenix_storage::ToolLedgerRepository> =
        match surreal.as_ref() {
            Some(repositories) => repositories.tool_ledger.clone(),
            None => Arc::new(store.clone()),
        };
    let usage_repository: Arc<dyn phoenix_storage::UsageRepository> = match surreal.as_ref() {
        Some(repositories) => repositories.usage.clone(),
        None => Arc::new(store.clone()),
    };
    let audit_repository: Arc<dyn phoenix_storage::AuditReadRepository> = match surreal.as_ref() {
        Some(repositories) => repositories.audit.clone(),
        None => Arc::new(store.clone()),
    };
    let approval_repository: Arc<dyn phoenix_storage::ApprovalRepository> = match surreal.as_ref()
    {
        Some(repositories) => repositories.approvals.clone(),
        None => Arc::new(store.clone()),
    };
    let scheduled_job_repository: Arc<dyn phoenix_storage::ScheduledJobRepository> =
        match surreal.as_ref() {
            Some(repositories) => repositories.scheduled_jobs.clone(),
            None => Arc::new(store.clone()),
        };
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
    if let Some(repositories) = surreal.as_ref() {
        // The SurrealDB runtime reconciles conservatively through the repository
        // contract: a run nothing is executing is terminal. The SQLite path can
        // additionally recognize resumable root chats, which the Surreal runtime
        // does not attempt yet.
        let reconciled = reconcile_interrupted_runs(&repositories.runs).await?;
        if reconciled > 0 {
            tracing::warn!(
                count = reconciled,
                "runs interrupted by an earlier process stop were reconciled"
            );
        }
    } else {
        let recovery = store.recover_in_flight_runs().await?;
        if recovery.total() > 0 {
            tracing::warn!(
                failed = recovery.failed,
                cancelled = recovery.cancelled,
                resumable = recovery.resumable,
                "reconciled runs interrupted by an earlier process stop"
            );
        }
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
    let (tools, mut plugin_host, plugin_statuses) =
        setup::build_tooling(&config, store.clone(), /*ignore_rules*/ false)
            .await
            .map_err(|error| error.to_string())?;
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
    tracing::info!(%address, database = %database.display(), "Phoenix local workspace listening");
    let cancellation = tokio_util::sync::CancellationToken::new();
    spawn_skill_curator(&config, cancellation.clone());
    spawn_memory_maintenance(&config, &memory_repository, cancellation.clone());
    spawn_memory_sentinel(&config, &memory_repository, cancellation.clone());
    // The scheduler and the HTTP API share one automation service, so a job the API runs is
    // recorded exactly like a job the scheduler runs.
    let automation_repository: Arc<dyn phoenix_storage::AutomationRepository> =
        match surreal.as_ref() {
            Some(repositories) => repositories.automations.clone(),
            None => Arc::new(store.clone()),
        };
    let automations = build_automation_service_with_repositories(
        &config,
        store.clone(),
        automation_repository,
        memory_repository.clone(),
        models.clone(),
        tools.clone(),
    );
    let automation_worker = spawn_automation_scheduler(
        automations.clone(),
        config.automations.tick_seconds,
        cancellation.clone(),
    );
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
        let mut agent = phoenix_agent::AgentRunner::new(
            store.clone(),
            config.clone(),
            models.clone(),
            tools.clone(),
        )
        .with_memory_repository(memory_repository.clone());
        if let Some(repositories) = surreal.as_ref() {
            agent = agent
                .with_conversation_repository(repositories.conversations.clone())
                .with_run_repository(repositories.runs.clone())
                .with_task_repository(repositories.tasks.clone())
                .with_tool_ledger_repository(repositories.tool_ledger.clone());
        }
        let agent = match letta.clone() {
            Some(service) => agent.with_letta(service),
            None => agent,
        };
        // Keep the executor's task lease and run-linkage reads on the same
        // repository as the scheduler. On SQLite this is the compatibility
        // implementation; a SurrealDB runtime can supply its owner-scoped adapter.
        let agent = agent.with_task_repository(task_repository.clone());
        let agent = agent.with_run_repository(run_repository.clone());
        let agent = agent.with_tool_ledger_repository(tool_ledger_repository.clone());
        let verifier = phoenix_orchestrator::acceptance::AcceptanceTaskVerifier::new(
            Arc::new(phoenix_orchestrator::acceptance::NoEvidenceCollector),
            "phoenix.no_evidence_configured",
        )?;
        let executor = Arc::new(
            phoenix_orchestrator::AgentTaskExecutor::new(agent, Arc::new(verifier), store.clone())
                .with_task_repository(task_repository.clone())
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
        phoenix_api::router_with_extras(
            store.clone(),
            config,
            models,
            tools,
            plugin_statuses,
            phoenix_api::Extras {
                automations: Some(automations),
                capture: capture_sink,
                letta,
                memory_repository: Some(memory_repository.clone()),
                conversation_repository: match surreal.as_ref() {
                    Some(repositories) => Some(repositories.conversations.clone()),
                    None => None,
                },
                session_search_repository: match surreal.as_ref() {
                    Some(repositories) => Some(repositories.session_search.clone()),
                    None => None,
                },
                context_window_repository: match surreal.as_ref() {
                    Some(repositories) => Some(repositories.context_windows.clone()),
                    None => None,
                },
                run_repository: Some(run_repository),
                task_repository: Some(task_repository),
                goal_contract_repository: match surreal.as_ref() {
                    Some(repositories) => Some(repositories.goal_contracts.clone()),
                    None => None,
                },
                tool_ledger_repository: Some(tool_ledger_repository),
                approval_repository: Some(approval_repository),
                identity_repository: match surreal.as_ref() {
                    Some(repositories) => Some(repositories.identity.clone()),
                    None => None,
                },
                ownership_repository: match surreal.as_ref() {
                    Some(repositories) => Some(repositories.ownership.clone()),
                    None => None,
                },
                usage_repository: Some(usage_repository),
                audit_repository: Some(audit_repository),
                scheduled_job_repository: Some(scheduled_job_repository),
                health_probe: surreal.as_ref().map(|repositories| {
                    Arc::new(SurrealHealthProbe {
                        engine: repositories.engine.clone(),
                    }) as Arc<dyn phoenix_api::HealthProbe>
                }),
            },
        ),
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
    if let Some(worker) = automation_worker {
        if let Err(error) = worker.await {
            tracing::error!(%error, "automation scheduler task panicked");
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

/// Mark the runs a previous process left open, through the backend-neutral contract.
///
/// Nothing is executing them: the process that owned them is gone, and the
/// reconciling process has no way to resume SurrealDB runs yet (the SQLite path
/// can recognize resumable root chats). A run that asked for cancellation is
/// cancelled; every other open run is failed with an `interrupted` classification
/// so it surfaces as stopped rather than lingering as a phantom active run.
async fn reconcile_interrupted_runs(
    repository: &Arc<dyn phoenix_storage::RunRepository>,
) -> Result<usize, Box<dyn std::error::Error>> {
    use std::str::FromStr;

    let mut reconciled = 0usize;
    for run in repository.list_active_runs().await? {
        let id = phoenix_core::RunId::from_str(&run.id)?;
        let next = if run.cancel_requested {
            phoenix_core::RunState::Cancelled
        } else {
            phoenix_core::RunState::Failed
        };
        repository
            .transition_state(id, next, Some("interrupted by an earlier process stop"))
            .await?;
        if !run.cancel_requested {
            let _ = repository.classify_run_failure(id, "interrupted").await;
        }
        reconciled += 1;
    }
    Ok(reconciled)
}

/// Exposes the SurrealDB engine's health check to the API's probe endpoints.
struct SurrealHealthProbe {
    engine: phoenix_storage_surrealdb::SurrealEngine,
}

impl phoenix_api::HealthProbe for SurrealHealthProbe {
    fn check(&self) -> futures_util::future::BoxFuture<'static, Result<(), String>> {
        let engine = self.engine.clone();
        Box::pin(async move {
            engine
                .health_check()
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// Build an automation service while injecting both durable schedules and agent memory.
///
/// The executor still receives the host runtime store for the operations whose repositories
/// have not yet been ported; memory and scheduler writes use their explicit backends.
pub fn build_automation_service_with_repositories(
    config: &Config,
    store: phoenix_storage::Store,
    automation_repository: std::sync::Arc<dyn phoenix_storage::AutomationRepository>,
    memory_repository: std::sync::Arc<dyn phoenix_storage::MemoryRepository>,
    models: phoenix_models::ModelRouter,
    tools: phoenix_tools::ToolRegistry,
) -> phoenix_automations::AutomationService {
    let agent =
        phoenix_agent::AgentRunner::new(store.clone(), config.clone(), models, tools.clone())
            .with_memory_repository(memory_repository)
            .with_run_repository(std::sync::Arc::new(store.clone()))
            .with_task_repository(std::sync::Arc::new(store.clone()))
            .with_tool_ledger_repository(std::sync::Arc::new(store.clone()))
            .with_audit_repository(std::sync::Arc::new(store.clone()));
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
