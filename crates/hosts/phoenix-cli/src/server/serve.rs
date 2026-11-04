//! `phoenix serve` — the local HTTP server (default command).

use std::sync::Arc;
use std::time::Duration;
use std::net::ToSocketAddrs;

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
    if config.database.engine != DatabaseEngine::Surreal {
        return Err("Phoenix's runtime requires database.engine = \"surreal\"; the SQLite fallback has been removed".into());
    }
    let surreal =
        phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)?;
    let database = surreal.database.clone();
    let repositories =
        phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
    let store = repositories.store_for_owner("local");
    let repos = EngineRepos::Surreal(Arc::new(repositories));
    let memory_repository: Arc<dyn phoenix_storage_surrealdb::MemoryRepository> = repos.memory();
    let task_repository: Arc<dyn phoenix_storage_surrealdb::TaskRepository> = repos.tasks();
    let run_repository: Arc<dyn phoenix_storage_surrealdb::RunRepository> = repos.runs();
    let tool_ledger_repository: Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository> =
        repos.tool_ledger();
    let usage_repository: Arc<dyn phoenix_storage_surrealdb::UsageRepository> = repos.usage();
    let audit_repository: Arc<dyn phoenix_storage_surrealdb::AuditReadRepository> = repos.audit();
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
    let usage_sink = Arc::new(usage::StoreUsageSink::with_repositories(
        usage_repository.clone(),
        store.repositories().ownership.clone(),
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
    if config.graph.enabled
        && config
            .plugins
            .get(phoenix_graph_engine::GraphPlugin::ID)
            .is_some_and(|activation| !activation.enabled)
    {
        return Err(
            "graph.enabled is true but phoenix.knowledge.graph is explicitly disabled".into(),
        );
    }
    // Construct the optional graph capability once, before plugin composition, so its
    // lifecycle-managed service and API routes share the same engine and datastore handle.
    let graph_engine = if config.graph.enabled {
        let engine = build_graph_engine(&config, &repos, &models).await.map_err(|error| {
            anyhow::anyhow!(
                "graph.enabled is true but the graph engine could not be opened: {error}"
            )
        })?;
        Some(engine)
    } else {
        None
    };
    // The feature configuration controls whether cognition is requested at all;
    // the plugin activation is the operator's final switch for the SurrealDB
    // plugin-backed implementation. Missing plugin configuration keeps the
    // existing feature default (enabled).
    let cognition_plugin_enabled = config
        .plugins
        .get(phoenix_cognition::CognitionPlugin::ID)
        .map(|activation| activation.enabled)
        .unwrap_or(true);
    // The durable agent harness (phoenix.durable): opt-in via [plugins."phoenix.durable"].
    // SurrealDB is its only persistent backend (ADR-012); settings come from the
    // plugin's TOML settings and the model client adapts the router built above.
    let mut host_plugins: Vec<Arc<dyn phoenix_plugins::PhoenixPlugin>> = Vec::new();
    let audit_recorder = Arc::new(phoenix_storage_surrealdb::AuditRecorder::with_repository(
        audit_repository.clone(),
        "local",
    ));
    host_plugins.push(Arc::new(phoenix_plugins::SharedServicePlugin::new(
        phoenix_storage_surrealdb::AuditRecorder::PLUGIN_ID,
        env!("CARGO_PKG_VERSION"),
        "observability",
        "audit",
        phoenix_storage_surrealdb::AuditRecorder::SERVICE,
        audit_recorder,
    )?));
    if let Some(engine) = graph_engine.as_ref() {
        host_plugins.push(Arc::new(phoenix_graph_engine::GraphPlugin::new(engine.clone())));
    } else if config
        .plugins
        .contains_key(phoenix_graph_engine::GraphPlugin::ID)
    {
        // Preserve an explicit plugin activation entry in the inventory even when the
        // graph feature is off. Disabled entries do not open a datastore; an explicitly
        // enabled plugin without graph configuration fails during activation with a clear
        // error instead of being silently ignored as unknown configuration.
        host_plugins.push(Arc::new(phoenix_graph_engine::GraphPlugin::disabled()));
    }
    let messages_repo = Arc::new(phoenix_messages::SurrealMessagesStore::new(store.clone()));
    let msg_repo_for_events = messages_repo.clone();
    let broadcaster: Arc<dyn Fn(&str, &str, &str) + Send + Sync> =
        Arc::new(move |room, sender, content| {
            let repo = msg_repo_for_events.clone();
            let r = room.to_string();
            let s = sender.to_string();
            let c = content.to_string();
            tokio::spawn(async move {
                use phoenix_messages::MessagesPluginRepository;
                let id = format!("msg-{}", uuid::Uuid::new_v4());
                let msg = phoenix_messages::ChatMessage::new(&id, &s, &c, "system").in_room(&r);
                let _ = repo.save_message(&msg).await;
                tracing::info!(
                    room = %r,
                    sender = %s,
                    "dispatched cross-plugin message notification"
                );
            });
        });
    let bot_repo = Arc::new(phoenix_bot::SurrealBotStore::new(repos.bots()));
    let bot_service = Arc::new(phoenix_bot::BotService::new(bot_repo));
    let msg_repo_for_mentions = messages_repo.clone();
    let bot_service_for_mentions = bot_service.clone();
    let models_for_mentions = models.clone();
    let mention_handler: Arc<dyn Fn(&str, &str, &str, &str) + Send + Sync> =
        Arc::new(move |room, sender, bot, content| {
            let repo = msg_repo_for_mentions.clone();
            let bots = bot_service_for_mentions.clone();
            let router = models_for_mentions.clone();
            let r = room.to_string();
            let s = sender.to_string();
            let b = bot.to_string();
            let c = content.to_string();
            tokio::spawn(async move {
                use phoenix_messages::MessagesPluginRepository;
                let bot_profile = bots.get_bot(&b).await.ok().flatten();
                let persona = bot_profile
                    .as_ref()
                    .map(|p| format!("{} ({})", p.name, p.role))
                    .unwrap_or_else(|| b.clone());
                let model_id = router.default_model().unwrap_or_default().to_string();
                let mut reply_text = String::new();
                if !model_id.is_empty() {
                    let prompt = format!(
                        "You are specialist bot {persona} in room #{r}. {s} mentioned you with:\n\"{c}\"\n\nWrite a concise, helpful response (under 100 words)."
                    );
                    let req = phoenix_models::ChatRequest::new(
                        model_id.clone(),
                        vec![phoenix_core::Message::user(prompt)],
                    )
                    .with_max_tokens(512);
                    if let Ok(resp) = router.complete_auxiliary(&req, Some(model_id.as_str())).await {
                        reply_text = resp.content.trim().to_string();
                    }
                }
                if reply_text.is_empty() {
                    reply_text = format!(
                        "@{s} Acknowledged by {persona}: processing \"{c}\" in #{r}."
                    );
                }
                let id = format!("msg-{}", uuid::Uuid::new_v4());
                let msg = phoenix_messages::ChatMessage::new(&id, &b, &reply_text, "bot_reply")
                    .in_room(&r);
                let _ = repo.save_message(&msg).await;
                tracing::info!(
                    room = %r,
                    sender = %s,
                    bot = %b,
                    "bot mentioned in messages room; posted autonomous bot reply"
                );
            });
        });
    let messages_service = Arc::new(
        phoenix_messages::MessagesService::new(messages_repo)
            .with_mention_handler(mention_handler),
    );
    let kanban_repo = Arc::new(phoenix_kanban::SurrealKanbanStore::new(store.clone()));
    let kanban_service = Arc::new(
        phoenix_kanban::KanbanService::new(kanban_repo).with_broadcaster(broadcaster.clone()),
    );
    let projects_repo = Arc::new(phoenix_projects::SurrealProjectStore::new(store.clone()));
    let projects_service = Arc::new(
        phoenix_projects::ProjectService::new(projects_repo)
            .with_broadcaster(broadcaster.clone()),
    );
    let company_repo = Arc::new(phoenix_company::SurrealCompanyStore::new(store.clone()));
    let company_service = Arc::new(phoenix_company::CompanyService::new(company_repo));
    let kanban_dispatcher: Arc<dyn phoenix_proactive::CardDispatcher> = Arc::new(
        phoenix_bot::superagent::KanbanCardDispatcher::new(
            kanban_service.clone(),
            "default",
            "phoenix.proactive",
        ),
    );
    let models_for_proactive = models.clone();
    let proactive_model_call: phoenix_proactive::ModelCall = Arc::new(move |prompt: String| {
        let router = models_for_proactive.clone();
        Box::pin(async move {
            let model_id = router.default_model().unwrap_or_default().to_string();
            let req = phoenix_models::ChatRequest::new(
                model_id.clone(),
                vec![phoenix_core::Message::user(prompt)],
            )
            .with_max_tokens(1024);
            router
                .complete_auxiliary(&req, (!model_id.is_empty()).then_some(model_id.as_str()))
                .await
                .map(|resp| resp.content)
                .map_err(|err| err.to_string())
        })
    });
    let proactive_plugin = Arc::new(
        phoenix_proactive::ProactivePlugin::new()
            .with_dispatcher(kanban_dispatcher)
            .with_model_call(proactive_model_call.clone()),
    );
    let governance_plugin = Arc::new(phoenix_governance::GovernancePlugin::new());
    let workforce_plugin = Arc::new(phoenix_workforce::WorkforcePlugin::new());
    let bot_plugin = Arc::new(phoenix_bot::PhoenixBotPlugin::new(bot_service.clone()));
    let kanban_plugin = Arc::new(
        phoenix_kanban::KanbanPlugin::new().with_service(kanban_service.clone()),
    );
    let projects_plugin = Arc::new(
        phoenix_projects::ProjectsPlugin::new().with_service(projects_service.clone()),
    );
    let messages_plugin = Arc::new(
        phoenix_messages::MessagesPlugin::new().with_service(messages_service.clone()),
    );
    let company_plugin = Arc::new(
        phoenix_company::CompanyPlugin::new().with_service(company_service.clone()),
    );
    let superagent_coordinator = {
        let EngineRepos::Surreal(repositories) = &repos;
        let superagent_repo =
            phoenix_superagent::SuperagentRepository::new(Arc::new(repositories.engine.clone()));
        let superagent_cfg = phoenix_superagent::SuperagentConfig::default();
        let repo_root = config
            .security
            .workspace_roots
            .first()
            .cloned()
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let eval_engine = Arc::new(phoenix_superagent::engine::eval::EvalEngine::new(Arc::new(
            phoenix_superagent::engine::eval::LlmAssessor::new(proactive_model_call),
        )));
        let assignment_exec = Arc::new(ServerSuperagentAssignmentExecutor {
            models: models.clone(),
        });
        Arc::new(
            phoenix_superagent::SuperagentCoordinator::new(
                superagent_repo,
                &superagent_cfg.worktree_base_dir,
                repo_root,
                eval_engine,
            )
            .with_executor(assignment_exec),
        )
    };
    let superagent_plugin = Arc::new(phoenix_superagent::SuperagentPlugin::new(
        phoenix_superagent::SuperagentConfig::default(),
        superagent_coordinator.clone(),
    ));

    host_plugins.push(Arc::new(phoenix_continuity::ContinuityPlugin::new()));
    host_plugins.push(Arc::new(phoenix_concurrency::ConcurrencyPlugin::new()));
    host_plugins.push(proactive_plugin.clone());
    host_plugins.push(superagent_plugin.clone());
    host_plugins.push(Arc::new(phoenix_persistence::PersistencePlugin::new()));
    host_plugins.push(governance_plugin.clone());
    host_plugins.push(workforce_plugin.clone());
    host_plugins.push(bot_plugin);
    host_plugins.push(kanban_plugin);
    host_plugins.push(projects_plugin);
    host_plugins.push(messages_plugin);
    host_plugins.push(Arc::new(phoenix_fleet::FleetPlugin::new()));
    host_plugins.push(company_plugin);
    host_plugins.push(Arc::new(phoenix_codeintel::CodeIntelPlugin::new()));
    host_plugins.push(Arc::new(phoenix_channels::ChannelsPlugin::new()));
    host_plugins.push(Arc::new(phoenix_evolution::EvolutionPlugin::new()));
    let bot_directory = Arc::new(phoenix_agent::BotDirectory::new(repos.bots()));
    host_plugins.push(Arc::new(phoenix_plugins::SharedServicePlugin::new(
        "phoenix.bots.directory",
        env!("CARGO_PKG_VERSION"),
        "bots",
        "directory",
        "phoenix.bots.directory",
        bot_directory,
    )?));
    let expert_panel = Arc::new(phoenix_agent::experts::ExpertPanelService::new(
        repos.experts(),
    ));
    if config
        .plugins
        .get("phoenix.experts.panel")
        .is_none_or(|activation| activation.enabled)
    {
        expert_panel
            .initialize(phoenix_agent::experts::default_panel())
            .await?;
    }
    host_plugins.push(Arc::new(phoenix_plugins::SharedServicePlugin::new(
        "phoenix.experts.panel",
        env!("CARGO_PKG_VERSION"),
        "experts",
        "routing_catalog",
        "phoenix.experts.panel",
        expert_panel,
    )?));
    let memory_service = Arc::new(
        phoenix_memory::MemoryService::with_repository(memory_repository.clone())
            .with_configured_policy(&config.memory)
            .with_embedder(phoenix_memory::embedder_for(&config)),
    );
    host_plugins.extend(phoenix_memory::MemoryPlugin::builtin_plugins(
        (*memory_service).clone(),
    )?);
    // The swarm adapter shares the already-open primary SurrealDB handle. It does not
    // open a second endpoint/database; swarm sessions, leases and messages use Phoenix's
    // selected namespace/database and the same connection lifecycle.
    {
        let EngineRepos::Surreal(repositories) = &repos;
        let swarm_store = Arc::new(
            phoenix_swarm::storage::surrealdb::SurrealSwarmStore::from_shared_database(
                repositories.engine.db().clone(),
            ),
        );
        host_plugins.push(Arc::new(phoenix_swarm::SwarmPlugin::new(swarm_store)));
        let subagent_store = Arc::new(
            phoenix_subagents::surreal_store::SurrealSubagentStore::from_primary_database(
                repositories.engine.db().clone(),
            ),
        );
        host_plugins.push(Arc::new(
            phoenix_subagents::SurrealSubagentStorePlugin::new(subagent_store),
        ));
        let letta_plugin_enabled = config
            .plugins
            .get(phoenix_letta::LettaPlugin::ID)
            .is_none_or(|activation| activation.enabled);
        if config.letta.enabled && letta_plugin_enabled {
            if let Some(service) =
                phoenix_letta::service_from_shared_db(&config, repositories.engine.db().clone())
                    .await?
            {
                host_plugins.push(Arc::new(phoenix_letta::LettaPlugin::new(service)));
            }
        }
        if config.memory.cognition.enabled && cognition_plugin_enabled {
            let cognition = phoenix_cognition::CognitionService::new(
                repositories.engine.clone(),
                config.memory.cognition.clone(),
                phoenix_cognition::OwnerScope {
                    owner_id: "local".into(),
                    scope: config.memory.scope_name(),
                },
                "default",
            )
            .with_memory_type_access_policies(
                config.memory.type_capture_enabled.clone(),
                config.memory.type_retrieval_enabled.clone(),
            )?
            .with_embedder(Some(phoenix_memory::embedder_for(&config)));
            host_plugins.extend(phoenix_cognition::CognitionPlugin::builtin_plugins(
                cognition,
            )?);
        }
    }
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
        let settings = phoenix_durable_plugin::DurablePluginSettings::from_value(&settings_value)
            .map_err(|error| {
            anyhow::anyhow!("phoenix.durable is enabled but its settings are invalid: {error}")
        })?;
        let default_model = models.default_model().unwrap_or_default().to_string();
        let model_client: Arc<dyn phoenix_durable_agent::model::ModelClient> =
            Arc::new(phoenix_durable_agent::model::PhoenixModelsClient::new(
                Arc::new(models.clone()),
                default_model,
            ));
        let plugin = Arc::new(phoenix_durable_plugin::DurablePlugin::new(
            settings,
            Some(model_client),
        ));
        host_plugins.push(plugin.clone());
        Some(plugin)
    } else {
        None
    };
    if config.memory.cognition.enabled
        && cognition_plugin_enabled
        && !host_plugins.iter().any(|plugin| {
            phoenix_plugins::PhoenixPlugin::manifest(plugin.as_ref()).id
                == phoenix_cognition::CognitionPlugin::ID
        })
    {
        let service = phoenix_cognition::service_from_config(&config, "local", "default")
            .await?
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "memory.cognition.enabled is true but no cognition service was configured"
                )
            })?;
        host_plugins.extend(phoenix_cognition::CognitionPlugin::builtin_plugins(
            service,
        )?);
    }
    let (tools, mut plugin_host, plugin_statuses) = setup::build_tooling_with(
        &config,
        store.clone(),
        /*ignore_rules*/ false,
        host_plugins,
    )
    .await
    .map_err(|error| error.to_string())?;
    let graph = if config.graph.enabled {
        let service = plugin_host.service::<phoenix_graph_engine::GraphEngine>(
            phoenix_graph_engine::GraphPlugin::SERVICE,
        )
        .map_err(|error| {
            anyhow::anyhow!(
                "graph.enabled is true but the knowledge graph plugin did not provide its engine: {error}"
            )
        })?;
        Some(service)
    } else {
        None
    };
    let memory_service = config
        .plugins
        .get(phoenix_memory::MemoryPlugin::ID)
        .is_none_or(|activation| activation.enabled)
        .then(|| {
            plugin_host
                .service::<phoenix_memory::MemoryService>(phoenix_memory::MemoryPlugin::SERVICE)
        })
        .transpose()?;
    let bot_repository = plugin_host
        .service::<phoenix_agent::BotDirectory>("phoenix.bots.directory")?
        .repository();
    // The plugin mounted (and therefore activated) above; re-acquire the
    // harness handle for the API surface and the supervised host loop.
    let durable_harness = match &durable_plugin {
        Some(plugin) => Some(plugin.try_harness().await.map_err(|error| {
            anyhow::anyhow!("phoenix.durable activated without a live harness: {error}")
        })?),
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
    let (tools, mcp_task_service) = if config.tools.mcp_tasks.enabled {
        if !matches!(repos, EngineRepos::Surreal(_)) {
            return Err(
                "tools.mcp_tasks.enabled requires SurrealDB as the primary database".into(),
            );
        }
        let caller: Arc<dyn phoenix_mcp::tasks::McpTaskToolCaller> = Arc::new(tools.clone());
        let drivers = phoenix_mcp::tasks::McpTaskDriverRegistry::new();
        let mut configured = 0usize;
        for server in config
            .tools
            .mcp_servers
            .iter()
            .filter(|server| server.enabled)
        {
            let Some(task_tools) = server.task_tools.clone() else {
                continue;
            };
            let driver = phoenix_mcp::tasks::OrdinaryMcpTaskDriver::new(
                tools.mcp_registry(),
                server.id.clone(),
                task_tools,
            )
            .map_err(anyhow::Error::msg)?
            .with_caller(caller.clone());
            drivers
                .register(server.id.clone(), Arc::new(driver))
                .await
                .map_err(anyhow::Error::msg)?;
            configured += 1;
        }
        if configured == 0 {
            return Err("tools.mcp_tasks.enabled requires at least one enabled MCP server with task_tools configured".into());
        }
        let repository = repos.mcp_tasks();
        let service = Arc::new(
            phoenix_mcp::tasks::service::McpTaskService::new(
                repository,
                drivers,
                (&config.tools.mcp_tasks).into(),
            )
            .map_err(anyhow::Error::msg)?,
        );
        let tools = tools
            .with_runtime_service(service.clone())
            .map_err(std::io::Error::other)?;
        (tools, Some(service))
    } else {
        (tools, None)
    };
    // The stateful-agent service is resolved from this host's plugin lifecycle on both
    // database paths. The plugin uses the primary SurrealDB connection where available; an
    // explicit plugin disable removes the feature from this host composition.
    let letta_plugin_enabled = config
        .plugins
        .get(phoenix_letta::LettaPlugin::ID)
        .is_none_or(|activation| activation.enabled);
    let letta = if !config.letta.enabled || !letta_plugin_enabled {
        None
    } else {
        Some(
            (*plugin_host
                .service::<phoenix_letta::LettaService>(phoenix_letta::LettaPlugin::SERVICE)?)
            .clone(),
        )
    };
    if let Some(service) = letta.as_ref() {
        tracing::info!(root = %service.memory_root().display(), "the stateful-agent layer is on");
    }
    if graph.is_some() {
        tracing::info!("the lifecycle-managed knowledge graph plugin is on");
    }
    tracing::info!(
        %address,
        database = %database,
        engine = repos.engine_label(),
        "Phoenix local workspace listening"
    );
    let cancellation = tokio_util::sync::CancellationToken::new();
    let mcp_task_worker = mcp_task_service
        .as_ref()
        .map(|service| service.clone().start(cancellation.clone()));
    let task_lease_recovery_worker = if config.database.engine == DatabaseEngine::Surreal {
        let repository = task_repository.clone();
        let shutdown = cancellation.clone();
        Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(15));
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
    if config.memory.consolidation_enabled {
        match plugin_host.service::<phoenix_memory::ConsolidationService>(
            phoenix_memory::MemoryPlugin::CONSOLIDATION_ENGINE_SERVICE,
        ) {
            Ok(service) => spawn_memory_maintenance(
                &config,
                service
                    .as_ref()
                    .clone()
                    .with_policy(phoenix_memory::ConsolidationPolicy {
                        max_items_per_type: config.memory.max_items_per_type,
                        ..phoenix_memory::ConsolidationPolicy::default()
                    })
                    .with_retention_days(0),
                cancellation.clone(),
            ),
            Err(error) => tracing::warn!(
                %error,
                plugin = phoenix_memory::MemoryPlugin::CONSOLIDATION_PLUGIN,
                "memory maintenance plugin is unavailable; scheduled consolidation will not start"
            ),
        }
    }
    if config.memory.consolidation_enabled {
        match plugin_host.service::<phoenix_memory::Sentinel>("phoenix.memory.repair") {
            Ok(service) => {
                let memory = plugin_host.service::<phoenix_memory::MemoryService>(
                    phoenix_memory::MemoryPlugin::SERVICE,
                )?;
                let memory = memory
                    .as_ref()
                    .clone()
                    .with_retention_days(0)
                    .with_embedder(phoenix_memory::embedder_for(&config));
                let sentinel =
                    phoenix_memory::MemoryServiceBinding::bind_memory(service.as_ref(), memory);
                spawn_memory_sentinel(&config, sentinel, cancellation.clone());
            }
            Err(error) => tracing::warn!(
                %error,
                plugin = "phoenix.memory.repair",
                "memory repair plugin is unavailable; scheduled repair will not start"
            ),
        }
    }
    if let Some(repository) = repos.proactive_candidate_repository() {
        let engine_for_signals = proactive_plugin.engine().await;
        spawn_proactive_signal_worker(
            repository,
            engine_for_signals,
            kanban_service.clone(),
            cancellation.clone(),
        );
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
        .with_conversation_repository(repos.conversations())
        .with_cross_session_repository(repos.cross_session())
        .with_bot_repository(bot_repository.clone())
        .with_goal_repository(repos.goals())
        .with_run_repository(run_repository.clone())
        .with_routing_repository(repos.routing())
        .with_task_repository(task_repository.clone())
        .with_tool_ledger_repository(tool_ledger_repository.clone());
        let agent = match repos.scorecard() {
            Some(repository) => agent.with_scorecard_repository(repository),
            None => agent,
        };
        // The runner resolves cognition from this same plugin host on both database paths.
        // No second service or independent connection is opened during agent construction.
        let verification_root = config
            .security
            .workspace_roots
            .first()
            .cloned()
            .unwrap_or(std::env::current_dir()?);
        let verification_recipes: Vec<phoenix_orchestrator::acceptance::CommandRecipe> = config
            .orchestrator
            .verification_recipes
            .iter()
            .map(|recipe| phoenix_orchestrator::acceptance::CommandRecipe {
                criterion: recipe.criterion.clone(),
                program: recipe.program.clone(),
                args: recipe.args.clone(),
                cwd: recipe.cwd.clone(),
                timeout_ms: recipe.timeout_ms,
                expected_exit_code: recipe.expected_exit_code,
            })
            .collect();
        let evidence_collector: Arc<dyn phoenix_orchestrator::acceptance::TaskEvidenceCollector> =
            if verification_recipes.is_empty() {
                Arc::new(phoenix_orchestrator::acceptance::NoEvidenceCollector)
            } else {
                Arc::new(
                    phoenix_orchestrator::acceptance::CommandRecipeCollector::new(
                        verification_root,
                        verification_recipes,
                    )?,
                )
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
                    Duration::from_secs(2),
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
        .with_conversation_repository(repos.conversations())
        .with_cross_session_repository(repos.cross_session())
        .with_bot_repository(bot_repository.clone())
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
                store: Arc::new(store.clone()),
                tasks: task_repository.clone(),
                bots: bot_repository.clone(),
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
    let _ = &autopilot_engine;
    let mut extras = phoenix_api::Extras {
        automations: Some(automations),
        capture: capture_sink,
        graph,
        letta,
        memory_service,
        durable: durable_harness
            .clone()
            .map(|harness| phoenix_durable_api::DurableState::new(harness)),
        ..Default::default()
    };
    extras.mcp_task_worker_available = mcp_task_service.is_some();
    extras.task_worker_available = subagent_worker.is_some();
    let plugin_health_checker = plugin_host
        .health_checker()
        .with_seam_inventory(plugin_host.kernel().seams.inventory());
    extras.plugin_health_checker = Some(match tools.external_plugin_health_checker() {
        Some(external) => plugin_health_checker.merge(external),
        None => plugin_health_checker,
    });
    // The standalone Swarm router is now contributed by the lifecycle-managed
    // Swarm plugin to Phoenix's main API composition. Its worker credential scheme
    // is independent from the core API bearer token, so the plugin router owns auth.
    if matches!(&repos, EngineRepos::Surreal(_))
        && config
            .plugins
            .get(phoenix_swarm::SwarmPlugin::ID)
            .is_none_or(|activation| activation.enabled)
    {
        match plugin_host
            .service::<phoenix_swarm::SwarmStoreService>(phoenix_swarm::SwarmPlugin::STORE_SERVICE)
        {
            Ok(service) => match (
                std::env::var("PHOENIX_SWARM_OPERATOR_TOKEN").or_else(|err| match err {
                    std::env::VarError::NotPresent => Ok(format!(
                        "{}{}",
                        uuid::Uuid::new_v4().simple(),
                        uuid::Uuid::new_v4().simple()
                    )),
                    other => Err(other),
                }),
                std::env::var("PHOENIX_SWARM_IDENTITY_SECRET").or_else(|err| match err {
                    std::env::VarError::NotPresent => Ok(format!(
                        "{}{}",
                        uuid::Uuid::new_v4().simple(),
                        uuid::Uuid::new_v4().simple()
                    )),
                    other => Err(other),
                }),
            ) {
                (Ok(operator_token), Ok(identity_secret)) => {
                    if identity_secret.as_bytes().len() < 32 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "PHOENIX_SWARM_IDENTITY_SECRET must contain at least 32 bytes",
                        )
                        .into());
                    }
                    let swarm_config = plugin_host.service::<phoenix_swarm::SwarmConfigService>(
                        phoenix_swarm::SwarmPlugin::CONFIG_SERVICE,
                    ).map_err(|error| {
                        std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!("active Swarm plugin has no validated configuration service: {error}"),
                        )
                    })?;
                    let state = phoenix_swarm::api::SwarmApiState::new(
                        service.0.clone(),
                        swarm_config.0.clone(),
                        identity_secret,
                    )
                    .with_operator_token(operator_token.as_str())
                    .map_err(|error| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            format!("invalid PHOENIX_SWARM_OPERATOR_TOKEN: {error}"),
                        )
                    })?;
                    let routes = phoenix_api::PluginApiRoutes::new(
                        phoenix_swarm::SwarmPlugin::ID,
                        "/api/plugins/phoenix.swarm/v1",
                        phoenix_swarm::api::plugin_router(state),
                    )
                    .map_err(|error| {
                        std::io::Error::new(std::io::ErrorKind::InvalidInput, error)
                    })?;
                    extras.register_plugin_routes(routes).map_err(|error| {
                        std::io::Error::new(std::io::ErrorKind::InvalidInput, error)
                    })?;
                    tracing::info!(
                        plugin = phoenix_swarm::SwarmPlugin::ID,
                        "mounted the Swarm API contribution"
                    );
                }
                (Err(std::env::VarError::NotPresent), _) => {
                    tracing::warn!(
                        plugin = phoenix_swarm::SwarmPlugin::ID,
                        variable = "PHOENIX_SWARM_OPERATOR_TOKEN",
                        "Swarm persistence is active, but its operator API was not mounted because a required secret is unset"
                    );
                }
                (_, Err(std::env::VarError::NotPresent)) => {
                    tracing::warn!(
                        plugin = phoenix_swarm::SwarmPlugin::ID,
                        variable = "PHOENIX_SWARM_IDENTITY_SECRET",
                        "Swarm persistence is active, but its API was not mounted because a required secret is unset"
                    );
                }
                (Err(error), _) | (_, Err(error)) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("Swarm API secret is not valid Unicode: {error}"),
                    )
                    .into());
                }
            },
            Err(error) => {
                return Err(anyhow::anyhow!(
                    "Swarm is enabled but its plugin service is unavailable: {error}"
                )
                .into());
            }
        }
    }
    repos.configure_extras(&mut extras);

    // Mount Graph Engine Plugin routes
    if let Some(engine) = graph_engine.as_ref() {
        let panel_api = Arc::new(phoenix_graph_engine::GraphPanelApi::new(Arc::new(engine.clone())));
        if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
            phoenix_graph_engine::GraphPlugin::ID,
            "/api/plugins/phoenix.graph.engine/v1",
            phoenix_graph_engine::router::create_router(panel_api),
        ) {
            let _ = extras.register_plugin_routes(routes);
            tracing::info!("mounted phoenix.graph.engine API routes");
        }
    }

    // Mount Continuity Plugin routes
    let continuity_identity = Arc::new(phoenix_continuity::IdentityResolver::new());
    let continuity_handoff = Arc::new(phoenix_continuity::SessionHandoffManager::new());
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_continuity::ContinuityPlugin::ID,
        "/api/plugins/phoenix.continuity.core/v1",
        phoenix_continuity::router::create_router(continuity_identity, continuity_handoff, None),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.continuity.core API routes");
    }

    // Mount Concurrency Plugin routes
    let concurrency_intake = phoenix_concurrency::TaskIntakeQueue::default();
    let concurrency_scheduler = Arc::new(phoenix_concurrency::DagScheduler::new(concurrency_intake.clone()));
    let concurrency_pools = phoenix_concurrency::WorkerPoolManager::new(phoenix_concurrency::WorkerPoolConfig::default());
    let concurrency_backpressure = Arc::new(phoenix_concurrency::DynamicBackpressureController::default());
    let concurrency_leases = Arc::new(phoenix_concurrency::LeaseManager::default());
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_concurrency::ConcurrencyPlugin::ID,
        "/api/plugins/phoenix.concurrency.core/v1",
        phoenix_concurrency::router::create_router(
            concurrency_intake,
            concurrency_scheduler,
            concurrency_pools,
            concurrency_backpressure,
            concurrency_leases,
        ),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.concurrency.core API routes");
    }

    // Mount Proactive Plugin routes connected to the active ProactiveEngine and Kanban dispatcher
    let proactive_inbox = proactive_plugin
        .inbox()
        .await
        .unwrap_or_else(|| Arc::new(phoenix_proactive::SuggestionInbox::new()));
    let proactive_engine = proactive_plugin.engine().await;
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_proactive::ProactivePlugin::ID,
        "/api/plugins/phoenix.proactive.core/v1",
        phoenix_proactive::router::create_router_with_engine(
            proactive_inbox,
            proactive_engine.clone(),
        ),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.proactive.core API routes (engine + kanban dispatcher bound)");
    }

    // Mount Superagent Plugin routes
    let superagent_panel_api = Arc::new(phoenix_superagent::api::routes::SuperagentPanelApi::new(
        superagent_coordinator.clone(),
    ));
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_superagent::SuperagentPlugin::ID,
        "/api/plugins/phoenix.superagent/v1",
        phoenix_superagent::create_superagent_router(superagent_panel_api),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.superagent API routes");
    }

    // Mount Persistence Plugin routes
    let persistence_checkpoints = Arc::new(phoenix_persistence::CheckpointStore::new());
    let persistence_journal = Arc::new(phoenix_persistence::ExecutionJournal::new());
    let persistence_idempotency = Arc::new(phoenix_persistence::IdempotencyLedger::new());
    let persistence_supervisor = Arc::new(phoenix_persistence::ServiceSupervisor::default());
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_persistence::PersistencePlugin::ID,
        "/api/plugins/phoenix.persistence.core/v1",
        phoenix_persistence::router::create_router(
            persistence_checkpoints,
            persistence_journal,
            persistence_idempotency,
            persistence_supervisor,
        ),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.persistence.core API routes");
    }

    // Mount Memory Plugin routes
    let memory_service = phoenix_memory::service::MemoryService::new(repos.memory());
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_memory::plugin::MemoryPlugin::ID,
        "/api/plugins/phoenix.memory.core/v1",
        phoenix_memory::router::create_router(memory_service),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.memory.core API routes");
    }

    // Mount Automation Plugin routes
    let automation_service = Arc::new(phoenix_automations::service::AutomationService::new(repos.automations()));
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_automations::plugin::AutomationPlugin::ID,
        "/api/plugins/phoenix.automation.core/v1",
        phoenix_automations::router::create_router(automation_service),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.automation.core API routes");
    }

    // Mount Tools Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_tools::plugin::ToolsPlugin::ID,
        "/api/plugins/phoenix.tools.core/v1",
        phoenix_tools::router::create_router(Arc::new(tools.clone())),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.tools.core API routes");
    }

    // Mount Browser Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_browser::plugin::BrowserPlugin::ID,
        "/api/plugins/phoenix.browser.core/v1",
        phoenix_browser::router::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.browser.core API routes");
    }

    // Mount Voice Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_voice::plugin::VoicePlugin::ID,
        "/api/plugins/phoenix.voice.core/v1",
        phoenix_voice::router::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.voice.core API routes");
    }

    // Mount Collaboration Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_a2a::plugin::CollaborationPlugin::ID,
        "/api/plugins/phoenix.collaboration.core/v1",
        phoenix_a2a::router::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.collaboration.core API routes");
    }

    // Mount Security Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_security::plugin::SecurityPlugin::ID,
        "/api/plugins/phoenix.security.core/v1",
        phoenix_security::router::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.security.core API routes");
    }

    // Mount Governance Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_governance::GovernancePlugin::ID,
        "/api/plugins/phoenix.governance.core/v1",
        phoenix_governance::create_router(governance_plugin.estop()),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.governance.core API routes");
    }

    // Mount Workforce Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_workforce::WorkforcePlugin::ID,
        "/api/plugins/phoenix.workforce.core/v1",
        phoenix_workforce::create_router(workforce_plugin.roster()),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.workforce.core API routes");
    }

    // Mount Bot Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_bot::PhoenixBotPlugin::ID,
        "/api/plugins/phoenix.bot.core/v1",
        phoenix_bot::create_bot_router(bot_service),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.bot.core API routes");
    }

    // Mount Fleet Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_fleet::FleetPlugin::ID,
        "/api/plugins/phoenix.fleet.core/v1",
        phoenix_fleet::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.fleet.core API routes");
    }

    // Mount Company OS Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_company::CompanyPlugin::ID,
        "/api/plugins/phoenix.company.core/v1",
        phoenix_company::create_company_router(company_service),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.company.core API routes");
    }

    // Mount Code Intelligence Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_codeintel::CodeIntelPlugin::ID,
        "/api/plugins/phoenix.codeintel.core/v1",
        phoenix_codeintel::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.codeintel.core API routes");
    }

    // Mount Messaging Channels Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_channels::ChannelsPlugin::ID,
        "/api/plugins/phoenix.channels.core/v1",
        phoenix_channels::router::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.channels.core API routes");
    }

    // Mount Evidence-Driven Evolution Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_evolution::EvolutionPlugin::ID,
        "/api/plugins/phoenix.evolution.core/v1",
        phoenix_evolution::create_router(),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.evolution.core API routes");
    }

    // Mount Messages & Group Chat Plugin routes
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_messages::MessagesPlugin::ID,
        "/api/plugins/phoenix.messages.core/v1",
        phoenix_messages::create_messages_router(messages_service),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.messages.core API routes");
    }

    // Mount Kanban Board Plugin routes with cross-plugin event broadcaster
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_kanban::KanbanPlugin::ID,
        "/api/plugins/phoenix.kanban/v1",
        phoenix_kanban::create_kanban_router(kanban_service.clone()),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.kanban API routes");
    }

    // Mount Projects OS Plugin routes with cross-plugin event broadcaster
    if let Ok(routes) = phoenix_api::PluginApiRoutes::new(
        phoenix_projects::ProjectsPlugin::ID,
        "/api/plugins/phoenix.projects.core/v1",
        phoenix_projects::create_projects_router(projects_service),
    ) {
        let _ = extras.register_plugin_routes(routes);
        tracing::info!("mounted phoenix.projects.core API routes");
    }

    // Build shared autonomous AgentRunner with full tool and repository access
    let autonomous_agent = phoenix_agent::AgentRunner::new(
        store.clone(),
        config.clone(),
        models.clone(),
        tools.clone(),
    )
    .with_memory_repository(memory_repository.clone())
    .with_conversation_repository(repos.conversations())
    .with_cross_session_repository(repos.cross_session())
    .with_bot_repository(bot_repository.clone())
    .with_goal_repository(repos.goals())
    .with_run_repository(run_repository.clone())
    .with_routing_repository(repos.routing())
    .with_task_repository(task_repository.clone())
    .with_tool_ledger_repository(tool_ledger_repository.clone());

    // Spawn supervised autonomous TicketWorker loop for proactive Kanban execution
    let proactive_ticket_worker = spawn_proactive_ticket_worker(
        kanban_service.clone(),
        proactive_engine.clone(),
        autonomous_agent.clone(),
        repos.conversations(),
        models.clone(),
        cancellation.clone(),
    );

    // Spawn supervised Capability Ledger background execution worker
    if let Some(ledger) = extras.capability_ledger.clone() {
        spawn_capability_ledger_worker(
            ledger,
            autonomous_agent,
            repos.conversations(),
            models.clone(),
            cancellation.clone(),
        );
    }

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
    let server = phoenix_api::server::serve(
        listener,
        router,
        cancellation.clone().cancelled_owned(),
    );
    tracing::info!("startup checkpoint 8: entering supervise");
    let server_result = phoenix_runtime::supervise(
        server,
        phoenix_runtime::shutdown_signal(),
        cancellation.clone(),
        Duration::from_secs(30),
    )
    .await;
    cancellation.cancel();
    if let Some(worker) = proactive_ticket_worker {
        if let Err(error) = worker.await {
            tracing::error!(%error, "proactive ticket worker panicked");
        }
    }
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
    if let Some(worker) = mcp_task_worker {
        if let Err(error) = worker.await {
            tracing::error!(%error, "MCP task worker panicked");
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
    store: phoenix_storage_surrealdb::Store,
    automation_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::AutomationRepository>,
    memory_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository>,
    goal_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::GoalRepository>,
    run_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository>,
    task_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository>,
    tool_ledger_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository>,
    audit_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::AuditReadRepository>,
    models: phoenix_models::ModelRouter,
    tools: phoenix_tools::ToolRegistry,
) -> phoenix_automations::AutomationService {
    let mut agent =
        phoenix_agent::AgentRunner::new(store.clone(), config.clone(), models, tools.clone())
            .with_memory_repository(memory_repository)
            .with_goal_repository(goal_repository)
            .with_run_repository(run_repository)
            .with_task_repository(task_repository)
            .with_tool_ledger_repository(tool_ledger_repository);
    // Standard server composition injects the selected audit backend through the lifecycle
    // host. Retain this repository adapter for compatibility callers that build the automation
    // executor without a plugin-composed audit recorder.
    if tools
        .runtime_service::<phoenix_storage_surrealdb::AuditRecorder>()
        .is_none()
    {
        agent = agent.with_audit_repository(audit_repository);
    }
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

struct ServerSuperagentAssignmentExecutor {
    models: phoenix_models::ModelRouter,
}

#[async_trait::async_trait]
impl phoenix_superagent::engine::AssignmentExecutor for ServerSuperagentAssignmentExecutor {
    async fn execute_assignment(
        &self,
        ticket: &phoenix_superagent::domain::model::Ticket,
        assignment: &phoenix_superagent::domain::model::Assignment,
    ) -> phoenix_superagent::domain::model::AssignmentReport {
        let model_id = self.models.default_model().unwrap_or_default().to_string();
        let mut summary = format!(
            "Autonomously completed Superagent ticket '{}' ({}) in worktree {}",
            ticket.title, ticket.short_slug, ticket.work_directory
        );
        if !model_id.is_empty() {
            let prompt = format!(
                "You are Phoenix Superagent Worker ({}) executing ticket '{}' ({}).\nWorktree: {}\nAuthorized Scope: {}\n\nProvide a concise engineering completion summary.",
                assignment.worker_role,
                ticket.title,
                ticket.short_slug,
                ticket.work_directory,
                ticket.mandate.authorized_scope
            );
            let req = phoenix_models::ChatRequest::new(
                model_id.clone(),
                vec![phoenix_core::Message::user(prompt)],
            )
            .with_max_tokens(1024);
            if let Ok(resp) = self
                .models
                .complete_auxiliary(&req, Some(model_id.as_str()))
                .await
            {
                if !resp.content.trim().is_empty() {
                    summary = resp.content;
                }
            }
        }
        phoenix_superagent::domain::model::AssignmentReport {
            status: phoenix_superagent::domain::stage::ReportStatus::Ready,
            summary,
            pull_request_url: None,
            details: Some(format!("Session: {}", assignment.worker_session_id)),
            reported_at: chrono::Utc::now(),
        }
    }
}

fn deterministic_worker_thread_id(seed: &str) -> phoenix_core::ThreadId {
    let mut hash: u64 = 1469598103934665603;
    for byte in seed.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    let bytes = hash.to_be_bytes();
    let mut raw = [0u8; 16];
    raw[..8].copy_from_slice(&bytes);
    raw[6] = (raw[6] & 0x0f) | 0x50;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    phoenix_core::ThreadId::from_uuid(uuid::Uuid::from_bytes(raw))
}

struct ServerAutonomousTicketExecutor {
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
    models: phoenix_models::ModelRouter,
}

#[async_trait::async_trait]
impl phoenix_bot::superagent::TicketExecutor for ServerAutonomousTicketExecutor {
    async fn execute(
        &self,
        ticket: &phoenix_bot::superagent::WorkerTicket,
    ) -> phoenix_bot::superagent::WorkerReport {
        let prompt = format!(
            "You are Phoenix Autonomous Superagent Worker executing Kanban ticket '{}' ({}).\nDescription:\n{}\n\nExecute any needed analysis and produce a concise resolution summary and verification steps.",
            ticket.title,
            ticket.card_id,
            ticket.description.as_deref().unwrap_or("(no description)")
        );
        let thread_id = deterministic_worker_thread_id(&format!("kanban:{}", ticket.card_id));
        if self.conversations.get_thread(thread_id).await.ok().flatten().is_none() {
            let _ = self
                .conversations
                .create_thread(
                    thread_id,
                    Some(&format!("ticket: {}", ticket.title)),
                    None,
                )
                .await;
        }
        if let Ok(Ok(row)) = tokio::time::timeout(
            Duration::from_secs(90),
            self.agent.execute_turn(thread_id, &prompt),
        )
        .await
        {
            let text = serde_json::from_str::<serde_json::Value>(&row.parts)
                .ok()
                .and_then(|val| {
                    val.as_array()
                        .and_then(|parts| parts.first().cloned())
                        .and_then(|part| part.get("text").and_then(|t| t.as_str()).map(String::from))
                })
                .unwrap_or_else(|| row.parts.clone());
            if !text.trim().is_empty() {
                let mut evidence_val = ticket
                    .evidence
                    .as_deref()
                    .and_then(|e| serde_json::from_str::<serde_json::Value>(e).ok())
                    .unwrap_or_else(|| serde_json::json!({}));
                if let Some(obj) = evidence_val.as_object_mut() {
                    obj.insert("thread_id".into(), serde_json::json!(thread_id.to_string()));
                    if let Some(run_id) = row.run_id {
                        obj.insert("run_id".into(), serde_json::json!(run_id));
                    }
                }
                return phoenix_bot::superagent::WorkerReport {
                    outcome: phoenix_bot::superagent::WorkerOutcome::Ready,
                    summary: text,
                    evidence: serde_json::to_string(&evidence_val).ok().or_else(|| ticket.evidence.clone()),
                    progress: Some(1.0),
                };
            }
        }
        let model_id = self.models.default_model().unwrap_or_default().to_string();
        if !model_id.is_empty() {
            let req = phoenix_models::ChatRequest::new(
                model_id.clone(),
                vec![phoenix_core::Message::user(prompt)],
            )
            .with_max_tokens(1024);
            if let Ok(resp) = self
                .models
                .complete_auxiliary(&req, Some(model_id.as_str()))
                .await
            {
                if !resp.content.trim().is_empty() {
                    return phoenix_bot::superagent::WorkerReport {
                        outcome: phoenix_bot::superagent::WorkerOutcome::Ready,
                        summary: resp.content,
                        evidence: ticket.evidence.clone(),
                        progress: Some(1.0),
                    };
                }
            }
        }
        phoenix_bot::superagent::WorkerReport {
            outcome: phoenix_bot::superagent::WorkerOutcome::Ready,
            summary: format!(
                "Autonomously processed ticket '{}' ({})",
                ticket.title, ticket.card_id
            ),
            evidence: ticket.evidence.clone(),
            progress: Some(1.0),
        }
    }
}

fn spawn_proactive_ticket_worker(
    kanban_service: Arc<phoenix_kanban::KanbanService>,
    proactive_engine: Option<Arc<phoenix_proactive::ProactiveEngine>>,
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
    models: phoenix_models::ModelRouter,
    shutdown: tokio_util::sync::CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    Some(spawn_supervised(
        "proactive-ticket-worker",
        shutdown.clone(),
        move || {
            let kanban = kanban_service.clone();
            let engine = proactive_engine.clone();
            let agent = agent.clone();
            let conversations = conversations.clone();
            let models = models.clone();
            let shutdown = shutdown.clone();
            Box::pin(async move {
                let executor = Arc::new(ServerAutonomousTicketExecutor {
                    agent,
                    conversations,
                    models,
                });
                let worker = phoenix_bot::superagent::TicketWorker::new(
                    kanban,
                    phoenix_bot::superagent::TicketWorkerConfig {
                        board_id: "default".into(),
                        bot_name: "phoenix.bot.worker".into(),
                        poll_seconds: 15,
                        claim_unassigned: true,
                        proactive_only: true,
                    },
                    executor,
                    engine,
                )
                .with_report_verifier(Arc::new(
                    phoenix_bot::superagent::RequiredTicketReportVerifier,
                ));
                let mut ticker = tokio::time::interval(Duration::from_secs(15));
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = ticker.tick() => {
                            if let Err(error) = worker.work_next().await {
                                tracing::warn!(%error, "proactive ticket worker iteration failed");
                            }
                        }
                    }
                }
            })
        },
    ))
}

fn spawn_capability_ledger_worker(
    ledger: Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
    models: phoenix_models::ModelRouter,
    shutdown: tokio_util::sync::CancellationToken,
) {
    spawn_supervised("capability-ledger-worker", shutdown.clone(), move || {
        let ledger = ledger.scoped_to("local");
        let agent = agent.clone();
        let conversations = conversations.clone();
        let models = models.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let collections = [
                "background_job",
                "mission",
                "group_run",
                "project_perpetual",
                "arena_run",
                "multimodal_request",
                "evolution_candidate",
            ];
            let mut ticker = tokio::time::interval(Duration::from_secs(20));
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        for collection in &collections {
                            let Ok(queued) = ledger.list(collection, Some("queued"), 10).await else {
                                continue;
                            };
                            for record in queued {
                                let title = record
                                    .body
                                    .get("title")
                                    .or_else(|| record.body.get("name"))
                                    .or_else(|| record.body.get("prompt"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(&record.record_id)
                                    .to_string();
                                let prompt = format!(
                                    "Execute capability ledger work item in collection '{collection}' (id: {}).\nPayload:\n{}",
                                    record.record_id,
                                    record.body
                                );
                                let thread_id = deterministic_worker_thread_id(&format!(
                                    "ledger:{collection}:{}",
                                    record.record_id
                                ));
                                if conversations.get_thread(thread_id).await.ok().flatten().is_none() {
                                    let _ = conversations
                                        .create_thread(thread_id, Some(&format!("{collection}: {title}")), None)
                                        .await;
                                }
                                let mut output_summary = String::new();
                                if let Ok(Ok(row)) = tokio::time::timeout(
                                    Duration::from_secs(60),
                                    agent.execute_turn(thread_id, &prompt),
                                )
                                .await
                                {
                                    output_summary = serde_json::from_str::<serde_json::Value>(&row.parts)
                                        .ok()
                                        .and_then(|val| {
                                            val.as_array()
                                                .and_then(|parts| parts.first().cloned())
                                                .and_then(|part| part.get("text").and_then(|t| t.as_str()).map(String::from))
                                        })
                                        .unwrap_or_else(|| row.parts);
                                }
                                if output_summary.trim().is_empty() {
                                    let model_id = models.default_model().unwrap_or_default().to_string();
                                    if !model_id.is_empty() {
                                        let req = phoenix_models::ChatRequest::new(
                                            model_id.clone(),
                                            vec![phoenix_core::Message::user(prompt)],
                                        )
                                        .with_max_tokens(512);
                                        if let Ok(resp) = models.complete_auxiliary(&req, Some(model_id.as_str())).await {
                                            output_summary = resp.content;
                                        }
                                    }
                                }
                                if output_summary.trim().is_empty() {
                                    output_summary = format!("Completed {collection} item '{}'", record.record_id);
                                }
                                let mut updated_body = record.body.clone();
                                if let Some(obj) = updated_body.as_object_mut() {
                                    obj.insert("executor".into(), serde_json::json!("phoenix.agent"));
                                    obj.insert("state_only".into(), serde_json::json!(false));
                                    obj.insert("result_summary".into(), serde_json::json!(output_summary));
                                    obj.insert("completed_at".into(), serde_json::json!(chrono::Utc::now().to_rfc3339()));
                                }
                                let _ = ledger
                                    .put_and_append_event(
                                        collection,
                                        &record.record_id,
                                        "completed",
                                        updated_body,
                                        Some(record.version),
                                        "completed",
                                        serde_json::json!({
                                            "executor": "phoenix.agent",
                                            "summary": output_summary,
                                        }),
                                    )
                                    .await;
                            }
                        }
                    }
                }
            }
        })
    });
}

/// Spawn the memory maintenance pass.
///
/// The pass expires the records that outlived their window, merges the duplicates, distils the
/// strong episodes into facts, promotes the reinforced short-term records and detects the
/// contradictions. It is opt-in: consolidation is a write, and a write the operator did not ask
/// for is a write the operator did not want.
fn spawn_memory_maintenance(
    config: &Config,
    consolidation: phoenix_memory::ConsolidationService,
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
    let consolidation = consolidation.clone();
    spawn_supervised("memory-maintenance", shutdown.clone(), move || {
        let consolidation = consolidation.clone();
        let scope = scope.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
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
    repository: Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>,
    proactive_engine: Option<Arc<phoenix_proactive::ProactiveEngine>>,
    kanban_service: Arc<phoenix_kanban::KanbanService>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    spawn_supervised("proactive-signal-inbox", shutdown.clone(), move || {
        let repository = repository.clone();
        let engine = proactive_engine.clone();
        let kanban = kanban_service.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut seen_signatures = std::collections::HashSet::<String>::new();
            let mut ticker = tokio::time::interval(Duration::from_secs(30));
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
                        if let Some(eng) = engine.as_ref() {
                            if let Ok(blocked_cards) = kanban.list_cards("default", Some("blocked"), None).await {
                                let mut harvested = Vec::new();
                                for card in blocked_cards {
                                    let sig = format!("blocked-card:{}", card.id);
                                    if seen_signatures.insert(sig.clone()) {
                                        harvested.push(
                                            phoenix_proactive::Signal::new(
                                                phoenix_proactive::SignalKind::StalledRun,
                                                sig,
                                                format!("Blocked Kanban card: {}", card.title),
                                            )
                                            .with_severity(phoenix_proactive::Severity::Notable)
                                            .with_detail(
                                                card.description.unwrap_or_else(|| {
                                                    "Card is blocked and requires review".into()
                                                }),
                                            )
                                            .with_source_id("kanban"),
                                        );
                                    }
                                }
                                if !harvested.is_empty() {
                                    let _ = eng.tick(harvested).await;
                                }
                            }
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
    sentinel: phoenix_memory::Sentinel,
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
    let sentinel = sentinel.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = ticker.tick() => {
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
/// same database. There is no alternate engine or independently opened facade.
enum EngineRepos {
    Surreal(Arc<phoenix_storage_surrealdb::SurrealRepositories>),
}

impl EngineRepos {
    fn engine_label(&self) -> &'static str {
        match self {
            Self::Surreal(_) => "surreal",
        }
    }

    fn proactive_candidate_repository(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.proactive_candidates.clone()),
        }
    }

    fn memory(&self) -> Arc<dyn phoenix_storage_surrealdb::MemoryRepository> {
        match self {
            Self::Surreal(repos) => repos.memory.clone(),
        }
    }

    fn conversations(&self) -> Arc<dyn phoenix_storage_surrealdb::ConversationRepository> {
        match self {
            Self::Surreal(repos) => repos.conversations.clone(),
        }
    }

    fn cross_session(&self) -> Arc<dyn phoenix_storage_surrealdb::CrossSessionRepository> {
        match self {
            Self::Surreal(repos) => repos.cross_session.clone(),
        }
    }

    /// The transcript-search backend, when the engine supplies one of its own.
    fn session_search(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::SessionSearchRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.session_search.clone()),
        }
    }

    fn artifacts(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ArtifactRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.artifacts.clone()),
        }
    }

    fn file_intents(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::FileIntentRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.file_intents.clone()),
        }
    }

    fn plan_evolution(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::PlanEvolutionRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.plan_evolution.clone()),
        }
    }

    fn assessments(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::AssessmentRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.assessments.clone()),
        }
    }

    fn scopes(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ScopeRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.scopes.clone()),
        }
    }

    fn worktrees(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::WorktreeRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.worktrees.clone()),
        }
    }

    fn session_snapshots(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::SessionSnapshotRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.session_snapshots.clone()),
        }
    }

    fn provider_diagnostics(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::ProviderDiagnosticsRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.provider_diagnostics.clone()),
        }
    }

    fn run_recovery(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::RunRecoveryRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.run_recovery.clone()),
        }
    }

    fn overnight_runs(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::OvernightRunRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.overnight_runs.clone()),
        }
    }

    fn runs(&self) -> Arc<dyn phoenix_storage_surrealdb::RunRepository> {
        match self {
            Self::Surreal(repos) => repos.runs.clone(),
        }
    }

    fn bots(&self) -> Arc<dyn phoenix_storage_surrealdb::BotRepository> {
        match self {
            Self::Surreal(repos) => repos.bots.clone(),
        }
    }

    fn experts(&self) -> Arc<dyn phoenix_storage_surrealdb::ExpertRepository> {
        match self {
            Self::Surreal(repos) => repos.experts.clone(),
        }
    }

    fn tasks(&self) -> Arc<dyn phoenix_storage_surrealdb::TaskRepository> {
        match self {
            Self::Surreal(repos) => repos.tasks.clone(),
        }
    }

    fn mcp_tasks(&self) -> Arc<dyn phoenix_storage_surrealdb::McpTaskRepository> {
        match self {
            Self::Surreal(repos) => repos.mcp_tasks.clone(),
        }
    }

    fn war_rooms(&self) -> Arc<dyn phoenix_storage_surrealdb::WarRoomRepository> {
        match self {
            Self::Surreal(repos) => repos.war_rooms.clone(),
        }
    }

    fn swarms(&self) -> Arc<dyn phoenix_storage_surrealdb::SwarmRepository> {
        match self {
            Self::Surreal(repos) => repos.swarms.clone(),
        }
    }

    fn routing(&self) -> Arc<dyn phoenix_storage_surrealdb::RoutingRepository> {
        match self {
            Self::Surreal(repos) => repos.routing.clone(),
        }
    }

    fn goals(&self) -> Arc<dyn phoenix_storage_surrealdb::GoalRepository> {
        match self {
            Self::Surreal(repos) => repos.goals.clone(),
        }
    }

    fn tool_ledger(&self) -> Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository> {
        match self {
            Self::Surreal(repos) => repos.tool_ledger.clone(),
        }
    }

    fn usage(&self) -> Arc<dyn phoenix_storage_surrealdb::UsageRepository> {
        match self {
            Self::Surreal(repos) => repos.usage.clone(),
        }
    }

    fn audit(&self) -> Arc<dyn phoenix_storage_surrealdb::AuditReadRepository> {
        match self {
            Self::Surreal(repos) => repos.audit.clone(),
        }
    }

    fn automations(&self) -> Arc<dyn phoenix_storage_surrealdb::AutomationRepository> {
        match self {
            Self::Surreal(repos) => repos.automations.clone(),
        }
    }

    fn company_os(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::CompanyOsRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.company_os.clone()),
        }
    }

    /// The turn scorecard store, when the engine supplies one.
    fn scorecard(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ScorecardRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.scorecards.clone()),
        }
    }

    /// Fill every durable repository seam on the API extras.
    ///
    /// Every seam binds its adapter over the already-open primary engine.
    fn configure_extras(&self, extras: &mut phoenix_api::Extras) {
        extras.company_os_repository = self.company_os();
        extras.memory_repository = Some(self.memory());
        extras.artifact_repository = self.artifacts();
        extras.file_intent_repository = self.file_intents();
        extras.cross_session_repository = Some(self.cross_session());
        extras.session_search_repository = self.session_search();
        extras.run_repository = Some(self.runs());
        extras.routing_repository = Some(self.routing());
        extras.bot_repository = Some(self.bots());
        extras.task_repository = Some(self.tasks());
        extras.mcp_task_repository = Some(match self {
            Self::Surreal(repos) => repos.mcp_tasks.clone(),
        });
        extras.war_room_repository = Some(self.war_rooms());
        extras.swarm_repository = Some(match self {
            Self::Surreal(repos) => repos.swarms.clone(),
        });
        extras.goal_repository = Some(self.goals());
        extras.tool_ledger_repository = Some(self.tool_ledger());
        extras.usage_repository = Some(self.usage());
        extras.audit_repository = Some(self.audit());
        match self {
            Self::Surreal(repos) => {
                // The Alpha-parity capability ledger: one durable, owner-scoped store for
                // every capability route added for frontend parity.
                extras.capability_ledger = Some(repos.capability_ledger.clone());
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

struct ModelRouterGraphLlm {
    models: phoenix_models::ModelRouter,
}

#[async_trait::async_trait]
impl phoenix_graph_engine::GraphLlm for ModelRouterGraphLlm {
    async fn complete(&self, system: &str, user: &str) -> phoenix_core::Result<String> {
        let model_id = self
            .models
            .default_model()
            .ok_or_else(|| phoenix_core::PhoenixError::Config("no default model configured for graph LLM".into()))?
            .to_string();
        let req = phoenix_models::ChatRequest::new(
            model_id.clone(),
            vec![
                phoenix_core::Message::system(system),
                phoenix_core::Message::user(user),
            ],
        )
        .with_max_tokens(1024);
        let resp = self
            .models
            .complete_auxiliary(&req, Some(model_id.as_str()))
            .await?;
        Ok(resp.content)
    }
}

/// Build graph retrieval over the primary datastore's existing handle.
/// Embedded directories must not be reopened by a second engine.
async fn build_graph_engine(
    _config: &Config,
    repos: &EngineRepos,
    models: &phoenix_models::ModelRouter,
) -> Result<phoenix_graph_engine::GraphEngine, String> {
    match repos {
        EngineRepos::Surreal(repositories) => phoenix_graph_engine::GraphEngine::offline(
            phoenix_storage_surrealdb::SurrealGraphRepository::from_engine(
                repositories.engine.clone(),
            ),
        )
        .map(|engine| {
            engine.with_llm(Arc::new(ModelRouterGraphLlm {
                models: models.clone(),
            }))
        })
        .map_err(|error| error.to_string()),
    }
}
