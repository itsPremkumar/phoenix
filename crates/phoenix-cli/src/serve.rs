//! `phoenix serve` €” the local HTTP server (default command).

use std::sync::Arc;
use std::time::Duration;
use std::{future::IntoFuture, net::ToSocketAddrs, path::PathBuf};

use phoenix_config::Config;

use crate::config_watch;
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
    // The configuration watcher. A configuration file that needs a restart to take effect
    // is a configuration file that gets edited wrong: the operator changes the model,
    // saves, and waits for the process to come back.
    let live_config = std::sync::Arc::new(phoenix_config::LiveConfig::new(config.clone()));
    let config_watcher = config_watch::ConfigWatcher::new(
        config_path(),
        live_config.clone(),
    );
    {
        let watcher_shutdown = cancellation.clone();
        tokio::spawn(async move {
            watcher_shutdown.cancelled().await;
        });
    }
    let watcher_shutdown = cancellation.clone();
    tokio::spawn(async move {
        config_watcher.run(watcher_shutdown).await;
    });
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
        ).with_live_config(live_config.clone());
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
    // The wall-clock scheduler. A scheduled job runs through the same agent runtime as an
    // interactive turn, so it has the same tools, the same budget and the same approval
    // rules. It is off unless the operator turned it on.
    let cron_worker = if config.scheduler.enabled {
        let agent = phoenix_agent::AgentRunner::new(
            store.clone(),
            config.clone(),
            models.clone(),
            tools.clone(),
        ).with_live_config(live_config.clone());
        let settings = phoenix_orchestrator::scheduler::SchedulerSettings {
            tick: Duration::from_secs(config.scheduler.tick_seconds.clamp(1, 3600)),
            max_concurrency: config.scheduler.max_concurrent_jobs.clamp(1, 32),
            run_timeout: Duration::from_secs(config.scheduler.run_timeout_secs.clamp(1, 86_400)),
            catch_up: config.scheduler.catch_up,
            max_catch_up_age: Duration::from_secs(3600),
        };
        let scheduler = phoenix_orchestrator::scheduler::CronScheduler::new(
            store.clone(),
            Arc::new(agent),
            settings,
        );
        tracing::info!("the wall-clock scheduler is running");
        let scheduler_shutdown = cancellation.clone();
        Some(tokio::spawn(async move {
            scheduler.run(scheduler_shutdown).await;
        }))
    } else {
        None
    };
    // The messaging channels. A channel message becomes a turn in the same thread the
    // browser would show, with the same tools, budget and approval rules.
    let channels = phoenix_api::build_channel_manager(store.clone(), &config);
    let channel_worker = if config.channels.telegram.enabled
        || config.channels.discord.enabled
        || config.channels.slack.enabled
        || config
            .channels
            .webhook
            .values()
            .any(|webhook| webhook.enabled)
    {
        let worker_channels = channels.clone();
        let worker_store = store.clone();
        let worker_config = config.clone();
        let worker_models = models.clone();
        let worker_tools = tools.clone();
        let worker_shutdown = cancellation.clone();
        tracing::info!("the messaging channels are running");
        Some(tokio::spawn(async move {
            run_channel_loop(
                worker_channels,
                worker_store,
                worker_config,
                worker_models,
                worker_tools,
                worker_shutdown,
            )
            .await;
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
    if let Some(worker) = cron_worker {
        if let Err(error) = worker.await {
            tracing::error!(%error, "the scheduler task panicked");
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

/// Poll the messaging channels and run the messages as turns.
///
/// The loop is deliberately simple: poll each channel, drop what the policy says to
/// drop, run what is left as an ordinary turn, and queue the reply. A message that the
/// policy rejects is dropped **silently** — a rejection notice tells a stranger the bot
/// is there.
#[allow(clippy::too_many_arguments)]
async fn run_channel_loop(
    channels: std::sync::Arc<tokio::sync::RwLock<phoenix_channels::ChannelManager>>,
    store: phoenix_storage::Store,
    config: phoenix_config::Config,
    models: phoenix_models::ModelRouter,
    tools: phoenix_tools::ToolRegistry,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let agent = phoenix_agent::AgentRunner::new(store, config, models, tools);
    let mut ticker = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = ticker.tick() => {
                let adapters: Vec<_> = {
                    let manager = channels.read().await;
                    manager
                        .channels()
                        .into_iter()
                        .filter_map(|id| manager.adapter(&id))
                        .filter(|adapter| adapter.supports_polling())
                        .collect()
                };
                for adapter in adapters {
                    let messages = match adapter.poll().await {
                        Ok(messages) => messages,
                        Err(error) => {
                            tracing::warn!(error = %error, "a channel poll failed");
                            continue;
                        }
                    };
                    for message in messages {
                        let allowed = {
                            let manager = channels.read().await;
                            manager.should_answer(adapter.id(), &message)
                        };
                        if !allowed {
                            continue;
                        }
                        let thread_id = {
                            let manager = channels.read().await;
                            match manager
                                .resolve_thread(adapter.id(), &message.chat_id, "Channel conversation")
                                .await
                            {
                                Ok(thread_id) => thread_id,
                                Err(error) => {
                                    tracing::warn!(error = %error, "the channel thread could not be resolved");
                                    continue;
                                }
                            }
                        };
                        {
                            let manager = channels.read().await;
                            let _ = manager.record_inbound(&message, thread_id).await;
                        }
                        let reply = match agent.execute_turn(thread_id, &message.text).await {
                            Ok(row) => channel_reply_text(&row),
                            Err(error) => format!("The turn failed: {error}"),
                        };
                        let target = phoenix_channels::ChannelTarget::new(
                            adapter.id(),
                            message.chat_id.clone(),
                        );
                        let manager = channels.read().await;
                        let _ = manager
                            .enqueue(
                                &target,
                                &phoenix_channels::OutboundMessage::Text { text: reply },
                                message.idempotency_key.as_ref().map(|key| {
                                    format!("reply:{}:{}", thread_id, key)
                                }).as_deref(),
                            )
                            .await;
                    }
                }
                // Deliver whatever is queued.
                let manager = channels.read().await;
                if let Err(error) = manager.flush_outbox().await {
                    tracing::warn!(error = %error, "the channel outbox could not be flushed");
                }
            }
        }
    }
}

/// The text of a completed turn.
fn channel_reply_text(row: &phoenix_storage::MessageRow) -> String {
    let Ok(parts) = serde_json::from_str::<serde_json::Value>(&row.parts) else {
        return String::new();
    };
    let Some(parts) = parts.as_array() else {
        return String::new();
    };
    parts
        .iter()
        .filter_map(|part| part.get("text").and_then(serde_json::Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}
fn spawn_skill_curator(config: &Config, shutdown: tokio_util::sync::CancellationToken) {    if !config.learning.curator_enabled {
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

/// The configuration file the watcher follows.
///
/// The path is resolved the same way the loader resolves it, so the watcher watches the
/// file that was actually read.
fn config_path() -> PathBuf {
    if let Ok(path) = std::env::var("PHOENIX_CONFIG") {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }
    for candidate in ["phoenix.toml", "config.toml", ".phoenix.toml"] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return path;
        }
    }
    PathBuf::from("phoenix.toml")
}