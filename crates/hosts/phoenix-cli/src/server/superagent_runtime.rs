use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use async_trait::async_trait;
use phoenix_agent::{AgentLoopService, AgentTurnRequest, ScopedAgentTurnRequest};
use phoenix_core::{
    AuditActor, AuditEvent, AuditKind, AuditOutcome, Budget, BudgetSnapshot, BudgetTracker,
    ContentPart, RunId, ThreadId, ToolSpec,
};
use phoenix_storage_surrealdb::{
    AuditReadRepository, BotRepository, ConversationRepository, CrossSessionRepository,
    RunRepository, SessionMessageRow, ToolLedgerRepository, UsageRepository,
};
use phoenix_superagent::domain::{
    model::{Assignment, AssignmentReport, Ticket},
    stage::ReportStatus,
};
use phoenix_superagent::enforce::CapabilityGuard;
use phoenix_superagent::engine::{
    runtime::{AssignmentRuntimeBinding, RuntimeReadModel, RuntimeScope, TicketUsage},
    worker::{InputDelivery, WorkerContext},
    AssignmentExecutor,
};
use phoenix_superagent::{SuperagentConfig, SuperagentRepository};
use phoenix_tools::{ToolExecutionScope, ToolInvocation, ToolInvocationGuard, ToolRegistry};
use serde_json::{json, Value};

#[derive(Clone)]
pub struct RuntimeRepositories {
    pub conversations: Arc<dyn ConversationRepository>,
    pub runs: Arc<dyn RunRepository>,
    pub usage: Arc<dyn UsageRepository>,
    pub ledger: Arc<dyn ToolLedgerRepository>,
    pub audit: Arc<dyn AuditReadRepository>,
    pub bots: Arc<dyn BotRepository>,
    pub inbox: Arc<dyn CrossSessionRepository>,
}

pub fn configured_superagent(host: &phoenix_config::Config) -> Result<SuperagentConfig, String> {
    let settings = host
        .plugins
        .get(phoenix_superagent::SuperagentPlugin::ID)
        .map(|activation| activation.settings.clone())
        .unwrap_or_else(|| json!({}));
    let mut config: SuperagentConfig = serde_json::from_value(if settings.is_null() {
        json!({})
    } else {
        settings
    })
    .map_err(|error| format!("invalid Superagent settings: {error}"))?;
    config.enabled &= host
        .plugins
        .get(phoenix_superagent::SuperagentPlugin::ID)
        .is_none_or(|activation| activation.enabled);
    if !config.enabled {
        return Ok(config);
    }
    let allowed: Vec<_> = if host.security.workspace_roots.is_empty() {
        vec![std::env::current_dir().map_err(|error| error.to_string())?]
    } else {
        host.security.workspace_roots.clone()
    };
    let root = if config.repo_root == PathBuf::from(".") {
        allowed[0].clone()
    } else {
        config.repo_root.clone()
    };
    config.repo_root = root
        .canonicalize()
        .map_err(|_| "Superagent repository root is unavailable".to_string())?;
    let approved = allowed
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| config.repo_root.starts_with(root));
    if !approved {
        return Err("Superagent repository must be inside a host-approved workspace".into());
    }
    config.worktree_base_dir = if config.worktree_base_dir.is_absolute() {
        config.worktree_base_dir.clone()
    } else {
        config.repo_root.join(&config.worktree_base_dir)
    };
    if !config.worktree_base_dir.starts_with(&config.repo_root)
        || config
            .worktree_base_dir
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("Superagent worktree base must be contained in its approved repository".into());
    }
    config.validate()?;
    Ok(config)
}

struct HttpPanelAuthorizer {
    policy: Arc<phoenix_security::identity::RbacPolicy>,
    account_authentication: bool,
}

impl phoenix_superagent::router::PanelAuthorizer for HttpPanelAuthorizer {
    fn authorize(
        &self,
        request: &axum::extract::Request,
        scope: &RuntimeScope,
    ) -> Result<
        phoenix_superagent::router::TrustedPanelActor,
        phoenix_superagent::router::PanelAccessError,
    > {
        use phoenix_security::identity::{Action, Permission, Principal, PrincipalKind, Resource};
        use phoenix_superagent::router::{PanelAccessError, TrustedPanelActor};
        let principal = request
            .extensions()
            .get::<Principal>()
            .ok_or(PanelAccessError::Unauthenticated)?;
        if !principal.is_authenticated() {
            return Err(PanelAccessError::Unauthenticated);
        }
        let owner = if principal.can_own_resources() {
            principal.id.to_string()
        } else if principal.kind == PrincipalKind::Service {
            "local".into()
        } else {
            return Err(PanelAccessError::Forbidden);
        };
        if owner != scope.owner_id {
            return Err(PanelAccessError::Forbidden);
        }
        let path = request.uri().path();
        let read = matches!(
            *request.method(),
            axum::http::Method::GET | axum::http::Method::HEAD
        );
        let human_decision = !read && (path.ends_with("/approval") || path.ends_with("/review"));
        if human_decision
            && principal.kind != PrincipalKind::Session
            && !(!self.account_authentication && principal.kind == PrincipalKind::Service)
        {
            return Err(PanelAccessError::Forbidden);
        }
        let permission = if read {
            Permission::new(Resource::Plugins, Action::Read)
        } else if path.ends_with("/approval") {
            Permission::new(Resource::Approvals, Action::Write)
        } else if path.ends_with("/abort") {
            Permission::new(Resource::Runs, Action::Cancel)
        } else if path.ends_with("/retry") {
            Permission::new(Resource::Runs, Action::Execute)
        } else {
            Permission::new(Resource::Settings, Action::Write)
        };
        if !self.policy.allows(principal, permission) {
            return Err(PanelAccessError::Forbidden);
        }
        Ok(TrustedPanelActor {
            id: if principal.can_own_resources() {
                principal.id.to_string()
            } else {
                "local-operator".into()
            },
        })
    }
}

pub struct SuperagentComposition {
    pub plugin: Arc<phoenix_superagent::SuperagentPlugin>,
    pub executors: Vec<Arc<ServerSuperagentAssignmentExecutor>>,
    pub coordinators: Vec<Arc<phoenix_superagent::SuperagentCoordinator>>,
}

pub struct AdmissionReuseAdapter(pub Arc<phoenix_decisions::DecisionCacheService>);

impl phoenix_superagent::engine::intake::AdmissionReuse for AdmissionReuseAdapter {
    fn admission(
        &self,
        scope: &RuntimeScope,
        source: &str,
        thread: &str,
        policy_version: &str,
        input: &phoenix_superagent::gate::GateInput<'_>,
    ) -> Result<phoenix_superagent::gate::Admission, String> {
        let arguments = json!({"source":source,"thread":thread,"actor":input.actor.id,"actor_name":input.actor.display_name,
            "bot":input.actor_is_bot,"addressing":input.addressed,"listed":input.listed,
            "observes_all":input.scope_observes_all,"live_tickets":input.thread_has_live_tickets,
            "cells":input.cells,"mode_active":input.accept_mode_active,"source_enabled":input.source_enabled});
        self.0.resolve(
            &scope.key("decision-reuse", "gate"),
            "superagent.admission",
            &arguments,
            policy_version,
            || phoenix_superagent::gate::admit(input),
        )
    }
}

pub async fn compose_superagent(
    config: &phoenix_config::Config,
    settings: SuperagentConfig,
    repositories: &phoenix_storage_surrealdb::SurrealRepositories,
    models: &phoenix_models::ModelRouter,
    projects: &phoenix_projects::ProjectService,
) -> Result<SuperagentComposition, String> {
    let repository = SuperagentRepository::new(Arc::new(repositories.engine.clone()));
    let construct = |repository: SuperagentRepository,
                     settings: SuperagentConfig|
     -> Result<_, String> {
        let scoped = repositories.scoped_to(&repository.scope().owner_id);
        let executor = Arc::new(ServerSuperagentAssignmentExecutor::new(
            repository.clone(),
            settings.clone(),
            config.clone(),
            RuntimeRepositories {
                conversations: scoped.conversations,
                runs: scoped.runs,
                usage: scoped.usage,
                ledger: scoped.tool_ledger,
                audit: scoped.audit,
                bots: scoped.bots,
                inbox: scoped.cross_session,
            },
        )?);
        let router = models.clone();
        let selected_model = settings.execution.role_models.get("router").cloned();
        let call: phoenix_superagent::engine::eval::ModelAssessorFn = Arc::new(move |prompt| {
            let router = router.clone();
            let selected_model = selected_model.clone();
            Box::pin(async move {
                let model = selected_model
                    .as_deref()
                    .or_else(|| router.default_model())
                    .ok_or_else(|| "no router model is configured".to_string())?;
                let request = phoenix_models::ChatRequest::new(
                    model,
                    vec![phoenix_core::Message::user(prompt)],
                )
                .with_max_tokens(2048);
                router
                    .complete_auxiliary(&request, Some(model))
                    .await
                    .map(|response| response.content)
                    .map_err(|error| error.public_message())
            })
        });
        let eval = Arc::new(
            phoenix_superagent::engine::eval::EvalEngine::new(Arc::new(
                phoenix_superagent::engine::eval::LlmAssessor::new(call),
            ))
            .with_proposed_capabilities(settings.default_capabilities.clone())
            .with_model_call_observer(Arc::new(
                phoenix_superagent::cost_ledger::CostLedgerObserver::new(repository.clone()),
            )),
        );
        let coordinator = Arc::new(
            phoenix_superagent::SuperagentCoordinator::new(
                repository,
                &settings.worktree_base_dir,
                &settings.repo_root,
                eval,
            )
            .with_policy_max_capabilities(settings.policy_max_capabilities.clone())
            .with_max_workers(settings.clamped_max_workers())
            .with_eval_timeout_ms(settings.eval_timeout_ms)
            .with_executor(executor.clone())
            .with_delegation_handles(phoenix_superagent::delegation::DelegationHandles::default()),
        );
        coordinator.attach_runtime_read_model(executor.clone())?;
        Ok((coordinator, executor))
    };
    let (coordinator, executor) = construct(repository.clone(), settings.clone())?;
    let authorizer = Arc::new(HttpPanelAuthorizer {
        policy: Arc::new(
            phoenix_api::auth::build_policy(config).map_err(|error| error.public_message())?,
        ),
        account_authentication: config.auth.enabled,
    });
    let mut coordinators = vec![coordinator.clone()];
    let mut plugin = phoenix_superagent::SuperagentPlugin::new(settings.clone(), coordinator)
        .with_panel_authorizer(authorizer);
    let mut executors = vec![executor];
    if settings.enabled {
        for (id, project) in settings
            .projects
            .iter()
            .filter(|(_, project)| project.enabled)
        {
            project.validate(id)?;
            let canonical = projects
                .get_project(&project.owner_id, id)
                .await
                .map_err(|error| error.public_message())?;
            if canonical.status != phoenix_projects::ProjectStatus::Active
                || canonical.owner_id != project.owner_id
            {
                return Err(
                    "Superagent project reference is archived or owned by another account".into(),
                );
            }
            let scope = RuntimeScope {
                owner_id: project.owner_id.clone(),
                workspace: project.workspace.clone(),
                project: id.clone(),
            };
            let scoped_repository = repository.for_scope(scope)?;
            let mut instance = settings.clone();
            instance.projects.clear();
            instance.repo_root = if project.root == PathBuf::from(".") {
                settings.repo_root.clone()
            } else {
                project.root.clone()
            }
            .canonicalize()
            .map_err(|_| "configured project repository is unavailable".to_string())?;
            let approved_roots = if config.security.workspace_roots.is_empty() {
                vec![settings.repo_root.clone()]
            } else {
                config.security.workspace_roots.clone()
            };
            if !approved_roots
                .iter()
                .filter_map(|root| root.canonicalize().ok())
                .any(|root| instance.repo_root.starts_with(root))
            {
                return Err("project repository is outside the host-approved workspaces".into());
            }
            instance.worktree_base_dir = instance
                .repo_root
                .join("data/superagent/work")
                .join(scoped_repository.scope_id());
            instance.cron_sources = project.cron_sources.clone();
            instance.fs_watch_sources = project.fs_watch_sources.clone();
            if let Some(execution) = &project.execution {
                instance.execution = execution.clone();
            }
            if let Some(intelligence) = &project.intelligence {
                instance.intelligence = intelligence.clone();
            }
            if let Some(caps) = &project.default_capabilities {
                instance.default_capabilities = caps.clone();
            }
            if let Some(caps) = &project.policy_max_capabilities {
                instance.policy_max_capabilities = caps.clone();
            }
            instance
                .prompt_sections
                .extend(project.prompt_sections.clone());
            if !canonical.instructions.is_empty() {
                instance
                    .prompt_sections
                    .insert("project".into(), canonical.instructions);
            }
            if let Some(policy) = &project.policy {
                if instance.auto_schema {
                    scoped_repository.initialize_schema().await?;
                }
                if scoped_repository.get_active_policy().await?.is_none() {
                    scoped_repository
                        .save_policy(
                            &serde_json::from_value(policy.clone())
                                .map_err(|_| "invalid configured project policy".to_string())?,
                        )
                        .await?;
                }
            }
            let (coordinator, executor) = construct(scoped_repository, instance.clone())?;
            coordinators.push(coordinator.clone());
            plugin = plugin.with_project(id, instance, coordinator)?;
            executors.push(executor);
        }
    }
    Ok(SuperagentComposition {
        plugin: Arc::new(plugin),
        executors,
        coordinators,
    })
}

struct RuntimeServices {
    agent: Arc<AgentLoopService>,
    tools: ToolRegistry,
}

struct ActiveRegistration<'a> {
    active: &'a Mutex<HashMap<String, (RunId, Arc<ToolExecutionScope>)>>,
    assignment: String,
}

impl Drop for ActiveRegistration<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.lock() {
            active.remove(&self.assignment);
        }
    }
}

pub struct ServerSuperagentAssignmentExecutor {
    repository: SuperagentRepository,
    config: SuperagentConfig,
    host_config: phoenix_config::Config,
    repositories: RuntimeRepositories,
    services: OnceLock<RuntimeServices>,
    active: Mutex<HashMap<String, (RunId, Arc<ToolExecutionScope>)>>,
}

impl ServerSuperagentAssignmentExecutor {
    pub fn new(
        repository: SuperagentRepository,
        config: SuperagentConfig,
        host_config: phoenix_config::Config,
        repositories: RuntimeRepositories,
    ) -> Result<Self, String> {
        config.execution.validate()?;
        if !repositories.inbox.supports_transcript_receipts() {
            return Err("Superagent execution requires durable canonical inbox receipts".into());
        }
        Ok(Self {
            repository,
            config,
            host_config,
            repositories,
            services: OnceLock::new(),
            active: Mutex::new(HashMap::new()),
        })
    }

    pub fn attach(&self, agent: Arc<AgentLoopService>, tools: ToolRegistry) -> Result<(), String> {
        if !agent.0.supports_scoped_turns() {
            return Err(
                "selected agent-loop provider does not support restricted Superagent turns".into(),
            );
        }
        self.services
            .set(RuntimeServices { agent, tools })
            .map_err(|_| "Superagent runtime provider is already attached".into())
    }

    pub fn context_provider(
        &self,
        memory: Option<Arc<phoenix_memory::MemoryService>>,
        graph: Option<Arc<phoenix_graph_engine::GraphEngine>>,
    ) -> Arc<dyn phoenix_superagent::engine::runtime::ContextProvider> {
        Arc::new(super::superagent_intelligence::ServerContextProvider::new(
            self.repository.clone(),
            self.config.intelligence.clone(),
            memory,
            graph,
        ))
    }

    fn thread_id(&self, ticket_id: &str) -> Result<ThreadId, String> {
        let key = self.repository.scope().key("superagent-thread", ticket_id);
        uuid::Uuid::parse_str(&key)
            .map(ThreadId::from_uuid)
            .map_err(|error| error.to_string())
    }

    fn run_id(&self, assignment_id: &str) -> Result<RunId, String> {
        let key = self.repository.scope().key("superagent-run", assignment_id);
        uuid::Uuid::parse_str(&key)
            .map(RunId::from_uuid)
            .map_err(|error| error.to_string())
    }

    async fn execute_context(
        &self,
        ticket: &Ticket,
        assignment: &Assignment,
        context: &WorkerContext,
    ) -> Result<AssignmentReport, String> {
        let services = self
            .services
            .get()
            .ok_or_else(|| "canonical agent runtime is not ready".to_string())?;
        if &context.scope != self.repository.scope()
            || !context.request_from_trigger
            || context.original_request.trim().is_empty()
        {
            return Err("a sourced, owner-bound original request is required for execution".into());
        }
        let authority = self
            .repository
            .get_ticket_authority(&ticket.id)
            .await?
            .ok_or_else(|| "ticket has no sealed authority".to_string())?;
        if authority.mandate != context.mandate || assignment.ticket_id != ticket.id {
            return Err("worker context does not match its durable ticket authority".into());
        }
        let current = self
            .repository
            .get_active_assignment_for_ticket(&ticket.id)
            .await?
            .ok_or_else(|| "assignment is no longer active".to_string())?;
        if current.id != assignment.id {
            return Err("another assignment owns this ticket".into());
        }
        let previous = self
            .repository
            .list_ticket_runtime_bindings(&ticket.id)
            .await?;
        let root = prepare_git_worktree(
            &self.config.repo_root,
            &self.config.worktree_base_dir,
            &ticket.short_slug,
            !previous.is_empty(),
            Duration::from_secs(self.config.limits.prepare_timeout_seconds.min(600)),
        )
        .await?;
        if PathBuf::from(&ticket.work_directory) != root {
            return Err("prepared checkout differs from the ticket's sealed directory".into());
        }
        let thread_id = self.thread_id(&ticket.id)?;
        if self
            .repositories
            .conversations
            .get_thread(thread_id)
            .await
            .map_err(|error| error.to_string())?
            .is_none()
        {
            self.repositories
                .conversations
                .create_thread(
                    thread_id,
                    Some(&ticket.title),
                    Some(&root.to_string_lossy()),
                )
                .await
                .map_err(|error| error.to_string())?;
        }
        self.repositories
            .conversations
            .set_thread_session_name(thread_id, &format!("superagent-worker-{}", ticket.id))
            .await
            .map_err(|error| error.to_string())?;
        let run_id = self.run_id(&assignment.id)?;
        let bot = self
            .config
            .execution
            .role_bots
            .get(&assignment.worker_role)
            .cloned()
            .or_else(|| self.config.execution.worker_bot.clone());
        let model = self
            .config
            .execution
            .role_models
            .get(&assignment.worker_role)
            .or_else(|| self.config.execution.role_models.get("worker"))
            .cloned();
        let binding = self
            .repository
            .get_runtime_binding(&assignment.id)
            .await?
            .unwrap_or(AssignmentRuntimeBinding {
                ticket_id: ticket.id.clone(),
                assignment_id: assignment.id.clone(),
                thread_id: thread_id.to_string(),
                run_id: run_id.to_string(),
                scope: context.scope.clone(),
                policy_version: context.mandate.version.clone(),
                bot_id: bot.clone(),
                model: model.clone(),
                at: chrono::Utc::now().to_rfc3339(),
                ..Default::default()
            });
        self.repository.bind_assignment_runtime(&binding).await?;
        let usage = self.ticket_usage(&ticket.id).await?;
        let caps = context.mandate.capabilities.clone();
        if caps.spend_cap.is_some() && !usage.cost_is_known && !usage.run_ids.is_empty() {
            return Err(
                "ticket usage has unpriced observations; further capped spending is refused".into(),
            );
        }
        let budget = Budget {
            max_steps: (caps.max_turns > 0).then_some(caps.max_turns as u64),
            max_wall_clock_secs: (caps.max_wall_ms > 0).then_some(caps.max_wall_ms / 1000),
            max_cost_micros: caps.spend_cap,
            ..Default::default()
        }
        .most_restrictive(Budget::interactive());
        let observer = Arc::new(BudgetTracker::from_snapshot(
            budget,
            BudgetSnapshot {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                cost_micros: usage.cost_micros,
                // Observations aggregated here carry no in-flight reservation
                // or indeterminate marker; unpriced capped usage is already
                // refused above.
                reserved_cost_micros: 0,
                cost_indeterminate: false,
                steps: usage.model_steps,
                tool_calls: usage.tool_calls,
                elapsed_ms: 0,
            },
        ));
        observer.check().map_err(|error| error.to_string())?;
        let processes = Arc::new(ToolExecutionScope::new());
        self.active
            .lock()
            .map_err(|_| "runtime supervision lock poisoned".to_string())?
            .insert(assignment.id.clone(), (run_id, processes.clone()));
        let _registration = ActiveRegistration {
            active: &self.active,
            assignment: assignment.id.clone(),
        };
        let guard = Arc::new(AssignmentGuard {
            binding: binding.clone(),
            capabilities: CapabilityGuard::new(caps.clone()),
            repository: self.repository.clone(),
            repositories: self.repositories.clone(),
            processes: processes.clone(),
            require_os: self.config.execution.require_os_sandbox,
        });
        for input in &context.pending_inputs {
            self.deliver_worker_input(ticket, assignment, input).await?;
        }
        let result = services
            .agent
            .0
            .execute_scoped_turn(ScopedAgentTurnRequest {
                turn: AgentTurnRequest {
                    thread_id,
                    content: context.original_request.clone(),
                    cancellation: Some(context.cancellation.clone()),
                    ..Default::default()
                },
                run_id,
                parent_run_id: None,
                owner_id: context.scope.owner_id.clone(),
                scope_id: Some(self.repository.scope_id()),
                workspace_root: root.clone(),
                model,
                bot,
                budget,
                inherited_budget: Some(observer),
                guard: guard.clone(),
                processes: processes.clone(),
                process_policy: self.config.execution.require_os_sandbox.then(|| {
                    let mut policy =
                        phoenix_tools::SandboxPolicy::workspace_write(vec![root.clone()]);
                    policy.network_access = false;
                    policy
                }),
                instructions: context.system_prompt.clone(),
                allow_delegation: false,
            })
            .await
            .map_err(|error| error.public_message());
        let output = match result {
            Ok(output) => output,
            Err(error) => {
                processes.terminate_all().await;
                return Err(error);
            }
        };
        if output.run_id.as_deref() != Some(run_id.to_string().as_str())
            || output.thread_id != thread_id.to_string()
        {
            return Err("agent provider returned output belonging to another run or thread".into());
        }
        let run = self
            .repositories
            .runs
            .get_run(run_id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "agent output has no durable run".to_string())?;
        if run.state != "completed" || run.cancel_requested {
            return Err("agent run did not complete normally".into());
        }
        let messages = self
            .repositories
            .conversations
            .list_run_messages(&run_id.to_string(), 500)
            .await
            .map_err(|error| error.to_string())?;
        if !messages
            .iter()
            .any(|message| message.id == output.message_id && message.role == "assistant")
        {
            return Err("agent output has no owner-scoped transcript evidence".into());
        }
        let background = processes
            .wait_until_idle(
                &context.cancellation,
                Duration::from_secs(self.config.limits.background_job_timeout_seconds.min(1800)),
            )
            .await?;
        if background
            .iter()
            .any(|process| process.exit_code != Some(0))
        {
            return Err("an owned background process failed or has an unknown exit outcome".into());
        }
        for input in &context.pending_inputs {
            if self.deliver_worker_input(ticket, assignment, input).await? == InputDelivery::Taken {
                self.repository
                    .mark_worker_input_consumed(&input.id)
                    .await?;
            }
        }
        let summary = message_text(&output.parts);
        if summary.trim().is_empty() {
            return Err("agent returned no textual result".into());
        }
        if self.config.execution.completion_checks.is_empty() {
            // No acceptance command is configured. Do not silently block every
            // assignment: with the explicit attested policy, record the agent's
            // textual result as labelled attestation evidence and run it through
            // the same trusted acceptance evaluator. `measured` stays fail-closed
            // and is rejected at config validation when checks are missing.
            if self.config.execution.completion_policy
                == phoenix_superagent::config::CompletionPolicy::Measured
            {
                return Ok(AssignmentReport {
                    status: ReportStatus::Blocked,
                    summary:
                        "Measured completion is configured but no acceptance checks are available."
                            .into(),
                    pull_request_url: None,
                    details: Some(
                        json!({"run_id":run_id.to_string(), "completion_policy":"measured"})
                            .to_string(),
                    ),
                    reported_at: chrono::Utc::now(),
                });
            }
            use phoenix_orchestrator::acceptance::{
                evaluate_trusted_acceptance, EvidenceKind, EvidenceRecord,
            };
            let criterion = "agent attested completion".to_string();
            let evidence = EvidenceRecord {
                criterion: criterion.clone(),
                kind: EvidenceKind::ObservedFact,
                measured: true,
                source: format!("run:{}:attestation:{}", run.id, output.message_id),
                scope: String::new(),
                detail: bounded_text(
                    &format!(
                        "attested by the agent's textual result; no independent acceptance command is configured"
                    ),
                    400,
                ),
                recorded_at: chrono::Utc::now().timestamp(),
            };
            let accepted =
                evaluate_trusted_acceptance(&[criterion], &[evidence], "phoenix.superagent.host");
            return Ok(AssignmentReport {
                status: if accepted.passed() {
                    ReportStatus::Ready
                } else {
                    ReportStatus::Blocked
                },
                summary: bounded_text(&summary, 4000),
                pull_request_url: None,
                details: Some(
                    json!({
                        "run_id": run_id.to_string(),
                        "message_id": output.message_id,
                        "completion_policy": "attested",
                        "acceptance": accepted.to_value(),
                        "draft": bounded_text(&summary, 4000),
                    })
                    .to_string(),
                ),
                reported_at: chrono::Utc::now(),
            });
        }
        let measurements = self
            .measure_checks(
                &root,
                run_id,
                thread_id,
                guard,
                processes,
                &context.cancellation,
            )
            .await?;
        let criteria: Vec<_> = measurements
            .iter()
            .map(|record| record.criterion.clone())
            .collect();
        let accepted = phoenix_orchestrator::acceptance::evaluate_trusted_acceptance(
            &criteria,
            &measurements,
            "phoenix.superagent.host",
        );
        Ok(AssignmentReport {
            status: if accepted.passed() {
                ReportStatus::Ready
            } else {
                ReportStatus::Blocked
            },
            summary: bounded_text(&summary, 4000),
            pull_request_url: None,
            details: Some(
                json!({"run_id":run_id.to_string(), "acceptance":accepted.to_value()}).to_string(),
            ),
            reported_at: chrono::Utc::now(),
        })
    }

    async fn measure_checks(
        &self,
        root: &Path,
        run: RunId,
        thread: ThreadId,
        guard: Arc<AssignmentGuard>,
        processes: Arc<ToolExecutionScope>,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<Vec<phoenix_orchestrator::acceptance::EvidenceRecord>, String> {
        use phoenix_orchestrator::acceptance::{EvidenceKind, EvidenceRecord};
        let services = self
            .services
            .get()
            .ok_or_else(|| "runtime provider disappeared".to_string())?;
        let tools = services
            .tools
            .with_workspace_roots(vec![root.into()])?
            .with_execution_scope(processes)
            .with_invocation_guard(guard);
        let mut evidence = Vec::new();
        for (index, check) in self.config.execution.completion_checks.iter().enumerate() {
            let arguments = json!({"program":check.program,"args":check.args,"cwd":check.cwd.as_deref().unwrap_or(".")});
            let call_id = format!("host-acceptance-{index}");
            let digest = phoenix_storage_surrealdb::contracts::tool_ledger::args_digest(&arguments);
            self.repositories
                .ledger
                .begin_tool_invocation(run, &call_id, "shell_exec", &digest, false)
                .await
                .map_err(|error| error.to_string())?;
            let outcome = tools
                .invoke(
                    ToolInvocation::new(&call_id, "shell_exec", arguments)
                        .with_context(Some(thread), Some(run))
                        .with_owner_id(Some(self.repository.scope().owner_id.clone()))
                        .with_origin(phoenix_tools::Origin::Automation)
                        .with_cancellation(cancellation.clone()),
                )
                .await;
            let output = outcome.output();
            self.repositories
                .ledger
                .finish_tool_invocation(
                    run,
                    &call_id,
                    if output.is_error {
                        phoenix_storage_surrealdb::ToolInvocationStatus::Failed
                    } else {
                        phoenix_storage_surrealdb::ToolInvocationStatus::Completed
                    },
                )
                .await
                .map_err(|error| error.to_string())?;
            let exit = output
                .structured
                .as_ref()
                .and_then(|value| value.get("exit_code"))
                .and_then(Value::as_i64);
            let criterion = if check.criterion.trim().is_empty() {
                format!("configured command {}", index + 1)
            } else {
                check.criterion.clone()
            };
            evidence.push(EvidenceRecord {
                criterion,
                kind: EvidenceKind::TestExitReport,
                measured: !output.is_error && !output.truncated && exit == Some(0),
                source: format!("run:{run}:call:{call_id}"),
                scope: format!(
                    "{}/{}/{}",
                    self.repository.scope().owner_id,
                    self.repository.scope().workspace,
                    self.repository.scope().project
                ),
                detail: format!("exit_code={exit:?}; truncated={}", output.truncated),
                recorded_at: chrono::Utc::now().timestamp(),
            });
        }
        Ok(evidence)
    }
}

#[async_trait]
impl AssignmentExecutor for ServerSuperagentAssignmentExecutor {
    fn is_ready(&self) -> bool {
        self.services.get().is_some()
    }
    fn requires_isolated_worktree(&self) -> bool {
        true
    }
    async fn execute_assignment(
        &self,
        _ticket: &Ticket,
        _assignment: &Assignment,
    ) -> AssignmentReport {
        blocked("host execution requires the preserved request and sealed context")
    }
    async fn execute_assignment_with_context(
        &self,
        ticket: &Ticket,
        assignment: &Assignment,
        context: &WorkerContext,
    ) -> AssignmentReport {
        self.execute_context(ticket, assignment, context)
            .await
            .unwrap_or_else(|error| blocked(&error))
    }
    async fn cancel_assignment(&self, assignment: &Assignment) -> Result<(), String> {
        let active = self
            .active
            .lock()
            .map_err(|_| "runtime supervision lock poisoned".to_string())?
            .remove(&assignment.id);
        if let Some((run, processes)) = active {
            processes.terminate_all().await;
            self.repositories
                .runs
                .request_run_cancellation(run)
                .await
                .map_err(|error| error.to_string())?;
            if let Some(services) = self.services.get() {
                services
                    .agent
                    .0
                    .request_run_cancellation(run)
                    .await
                    .map_err(|error| error.to_string())?;
            }
        } else if let Some(binding) = self.repository.get_runtime_binding(&assignment.id).await? {
            if let Ok(run) = binding.run_id.parse() {
                if self
                    .repositories
                    .runs
                    .get_run(run)
                    .await
                    .map_err(|error| error.to_string())?
                    .is_some()
                {
                    self.repositories
                        .runs
                        .request_run_cancellation(run)
                        .await
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(())
    }
    async fn deliver_worker_input(
        &self,
        ticket: &Ticket,
        _assignment: &Assignment,
        input: &phoenix_superagent::storage::repository::WorkerInputRecord,
    ) -> Result<InputDelivery, String> {
        let thread = self.thread_id(&ticket.id)?.to_string();
        let chunks = input_chunks(&ticket.id, input)?;
        let mut all_taken = true;
        let existing = self
            .repositories
            .inbox
            .list_session_messages(&thread, 500)
            .await
            .map_err(|error| error.to_string())?;
        for (id, body) in chunks {
            if self
                .repositories
                .inbox
                .session_input_receipt(&id)
                .await
                .map_err(|error| error.to_string())?
                .is_some_and(|receipt| receipt.thread_id == thread)
            {
                continue;
            }
            all_taken = false;
            if existing
                .iter()
                .any(|message| message.id == id && message.body != body)
            {
                return Err(
                    "input delivery identity was already bound to different context".into(),
                );
            }
            if !existing.iter().any(|message| message.id == id) {
                if let Err(error) = self
                    .repositories
                    .inbox
                    .insert_session_message(&SessionMessageRow {
                        id: id.clone(),
                        from_session_id: "phoenix.superagent".into(),
                        to_session_id: thread.clone(),
                        from_name: "superagent-context".into(),
                        to_name: format!("superagent-worker-{}", ticket.id),
                        body: body.clone(),
                        status: "delivered".into(),
                        reason: None,
                        sender_machine: "local".into(),
                        created_at: input.at.clone(),
                        expires_at: None,
                        read_at: None,
                    })
                    .await
                {
                    let retry = self
                        .repositories
                        .inbox
                        .list_session_messages(&thread, 500)
                        .await
                        .map_err(|error| error.to_string())?;
                    if !retry
                        .iter()
                        .any(|message| message.id == id && message.body == body)
                    {
                        return Err(error.to_string());
                    }
                }
            }
        }
        Ok(if all_taken {
            InputDelivery::Taken
        } else {
            InputDelivery::Queued
        })
    }
}

#[async_trait]
impl RuntimeReadModel for ServerSuperagentAssignmentExecutor {
    async fn ticket_usage(&self, ticket_id: &str) -> Result<TicketUsage, String> {
        let bindings = self
            .repository
            .list_ticket_runtime_bindings(ticket_id)
            .await?;
        if bindings.len() >= 512 {
            return Err("ticket accounting exceeds its bounded history window".into());
        }
        let mut usage = TicketUsage {
            cost_is_known: true,
            ..Default::default()
        };
        for binding in bindings {
            let run: RunId = binding
                .run_id
                .parse()
                .map_err(|_| "invalid canonical run binding".to_string())?;
            let Some(record) = self
                .repositories
                .runs
                .get_run(run)
                .await
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            usage.run_ids.push(record.id.clone());
            usage.input_tokens = usage
                .input_tokens
                .saturating_add(record.tokens_in.max(0) as u64);
            usage.output_tokens = usage
                .output_tokens
                .saturating_add(record.tokens_out.max(0) as u64);
            usage.cost_micros = usage
                .cost_micros
                .saturating_add(record.cost_micros.max(0) as u64);
            usage.model_steps = usage.model_steps.saturating_add(record.steps.max(0) as u64);
            usage.tool_calls = usage.tool_calls.saturating_add(
                self.repositories
                    .runs
                    .subtree_tool_call_count(run)
                    .await
                    .map_err(|error| error.to_string())?,
            );
            usage.cost_is_known &= record
                .model
                .as_ref()
                .and_then(|model| {
                    self.host_config
                        .models
                        .iter()
                        .find(|configured| &configured.id == model)
                })
                .is_some_and(|model| {
                    !model.pricing.is_zero() || model.tags.iter().any(|tag| tag == "cost:free")
                });
        }
        Ok(usage)
    }
}

struct AssignmentGuard {
    binding: AssignmentRuntimeBinding,
    capabilities: CapabilityGuard,
    repository: SuperagentRepository,
    repositories: RuntimeRepositories,
    processes: Arc<ToolExecutionScope>,
    require_os: bool,
}

#[async_trait]
impl ToolInvocationGuard for AssignmentGuard {
    fn check(&self, invocation: &ToolInvocation, spec: &ToolSpec) -> Result<(), String> {
        if invocation.owner_id.as_deref() != Some(self.binding.scope.owner_id.as_str())
            || invocation.thread_id.is_none()
            || invocation.run_id.is_none()
        {
            return Err("trusted worker caller identity is missing".into());
        }
        if invocation
            .arguments
            .get("ticket_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id != self.binding.ticket_id)
            || invocation
                .arguments
                .get("assignment_id")
                .and_then(Value::as_str)
                .is_some_and(|id| id != self.binding.assignment_id)
        {
            return Err("worker cannot act for another ticket or assignment".into());
        }
        if phoenix_tools::requests_escalation(&invocation.arguments) {
            return Err("a worker cannot request execution outside its sealed sandbox".into());
        }
        let write = spec.risk != phoenix_core::RiskLevel::ReadOnly;
        match invocation.tool.as_str() {
            "fs_read" | "fs_write" | "fs_list_dir" | "fs_find" | "fs_grep" | "view_image" => {
                if invocation
                    .arguments
                    .get("path")
                    .and_then(Value::as_str)
                    .is_none_or(|path| path == ".")
                    && !self
                        .capabilities
                        .capabilities()
                        .fs
                        .iter()
                        .any(|path| path.glob == "**" && (!write || path.write))
                {
                    return Err("root-level filesystem access is not in the sealed scope".into());
                }
                if invocation.arguments.get("path").and_then(Value::as_str) == Some(".") {
                    let mut arguments = invocation.arguments.clone();
                    arguments
                        .as_object_mut()
                        .expect("validated object")
                        .remove("path");
                    self.capabilities
                        .check_arguments(&arguments, write)
                        .map_err(|error| error.to_string())
                } else {
                    self.capabilities
                        .check_arguments(&invocation.arguments, write)
                        .map_err(|error| error.to_string())
                }
            }
            "apply_patch" => {
                let patch = invocation
                    .arguments
                    .get("patch")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "patch is missing".to_string())?;
                for path in
                    phoenix_apply_patch::patch_paths(patch).map_err(|error| error.to_string())?
                {
                    self.capabilities
                        .check_path(&path, true)
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            }
            "exec_command" | "shell_exec" => {
                if self.require_os && (!phoenix_sandbox::backend_available() || cfg!(windows)) {
                    return Err(
                        "the requested deny-network OS process sandbox is unavailable on this host"
                            .into(),
                    );
                }
                if !self
                    .capabilities
                    .capabilities()
                    .fs
                    .iter()
                    .any(|path| path.glob == "**" && path.write)
                {
                    return Err(
                        "process execution requires explicit whole-checkout filesystem authority"
                            .into(),
                    );
                }
                let words = phoenix_tools::shell_command_words(&invocation.arguments)
                    .ok_or_else(|| "a bounded program and argv are required".to_string())?;
                self.capabilities
                    .check_command(&words.join(" "))
                    .map_err(|error| error.to_string())
            }
            "write_stdin" | "process_manage" => {
                if let Some(id) = invocation
                    .arguments
                    .get("session_id")
                    .and_then(Value::as_u64)
                {
                    if !self
                        .processes
                        .snapshots()
                        .iter()
                        .any(|process| process.session_id as u64 == id)
                    {
                        return Err("process session is not owned by this ticket".into());
                    }
                }
                if invocation
                    .arguments
                    .get("yield_time_ms")
                    .and_then(Value::as_u64)
                    .is_some_and(|wait| wait > 5_000)
                {
                    return Err("worker foreground waits may not exceed five seconds".into());
                }
                Ok(())
            }
            "clarify"
            | "report_progress"
            | "context_history"
            | "context_window_read"
            | "context_history_search" => Ok(()),
            "superagent_worker_report"
                if invocation.arguments.get("status").and_then(Value::as_str) == Some("ready") =>
            {
                Err("ready reports require independent host acceptance evidence".into())
            }
            "superagent_worker_report"
            | "superagent_worker_attention"
            | "superagent_worker_follow"
            | "superagent_worker_ack"
            | "superagent_worker_handback"
            | "superagent_worker_unrelated"
            | "superagent_ticket_status"
            | "superagent_ticket_note" => {
                if invocation
                    .arguments
                    .get("ticket_id")
                    .and_then(Value::as_str)
                    != Some(self.binding.ticket_id.as_str())
                {
                    return Err("worker tools require this caller's own ticket identity".into());
                }
                Ok(())
            }
            _ => Err("this tool has no declared restricted-worker capability binding".into()),
        }
    }

    async fn record_attempt(
        &self,
        invocation: &ToolInvocation,
        allowed: bool,
    ) -> Result<(), String> {
        let mut run = invocation
            .run_id
            .ok_or_else(|| "worker run is missing".to_string())?;
        let root: RunId = self
            .binding
            .run_id
            .parse()
            .map_err(|_| "invalid sealed run binding".to_string())?;
        let mut reached = false;
        for _ in 0..=5 {
            let record = self
                .repositories
                .runs
                .get_run(run)
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "worker run has no owner-scoped durable record".to_string())?;
            if run == root {
                reached = true;
                break;
            }
            run = record
                .parent_run_id
                .as_deref()
                .ok_or_else(|| "run is not a descendant of this ticket".to_string())?
                .parse()
                .map_err(|_| "invalid run ancestry".to_string())?;
        }
        if !reached {
            return Err("worker run ancestry exceeds its delegation bound".into());
        }
        let active = self
            .repository
            .get_active_assignment_for_ticket(&self.binding.ticket_id)
            .await?
            .ok_or_else(|| "ticket assignment has ended".to_string())?;
        if active.id != self.binding.assignment_id
            || self
                .repository
                .get_pending_ticket_approval(&self.binding.ticket_id)
                .await?
                .is_some()
        {
            return Err("assignment no longer has current execution authority".into());
        }
        if self
            .repositories
            .bots
            .get_kill_switch()
            .await
            .map_err(|error| error.to_string())?
            .active
        {
            return Err("bot fleet kill switch is active".into());
        }
        let id = phoenix_superagent::ids::key(&[
            "worker-capability",
            &self.binding.run_id,
            &invocation.call_id,
            if allowed { "attempt" } else { "refusal" },
        ]);
        let mut event = AuditEvent::new(
            AuditKind::ToolAction,
            if allowed {
                AuditOutcome::Started
            } else {
                AuditOutcome::Blocked
            },
            if allowed {
                "capability.attempted"
            } else {
                "capability.refused"
            },
            format!("phoenix.superagent:{id}"),
            1,
        )
        .with_actor(AuditActor::Agent, &self.binding.assignment_id);
        event.id = id;
        event.run_id = invocation.run_id.map(|run| run.to_string());
        event.tool_name = Some(invocation.tool.clone());
        event.tool_call_id = Some(invocation.call_id.clone());
        self.repositories
            .audit
            .append(&self.binding.scope.owner_id, &event)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

fn blocked(reason: &str) -> AssignmentReport {
    AssignmentReport {
        status: ReportStatus::Blocked,
        summary: bounded_text(reason, 4000),
        pull_request_url: None,
        details: None,
        reported_at: chrono::Utc::now(),
    }
}

fn bounded_text(text: &str, characters: usize) -> String {
    text.chars().take(characters).collect()
}

fn message_text(parts: &str) -> String {
    serde_json::from_str::<Vec<ContentPart>>(parts)
        .map(|parts| {
            parts
                .iter()
                .filter_map(ContentPart::as_text)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn input_chunks(
    ticket_id: &str,
    input: &phoenix_superagent::storage::repository::WorkerInputRecord,
) -> Result<Vec<(String, String)>, String> {
    let encode = |text: &str| {
        json!({"input_id":input.id,"event":input.event,"text":text,"context_only":true}).to_string()
    };
    if encode("").len() > 1024 {
        return Err("input delivery metadata exceeds its bound".into());
    }
    let mut pieces = Vec::new();
    let mut text = String::new();
    for character in input.text.chars() {
        text.push(character);
        if encode(&text).len() > 3_500 {
            text.pop();
            pieces.push(std::mem::take(&mut text));
            text.push(character);
        }
    }
    if !text.is_empty() {
        pieces.push(text);
    }
    if pieces.is_empty() || pieces.len() > 64 {
        return Err("input delivery requires 1..=64 bounded context chunks".into());
    }
    Ok(pieces
        .into_iter()
        .enumerate()
        .map(|(index, text)| {
            let id = phoenix_superagent::ids::key(&[
                "worker-context-v2",
                ticket_id,
                &input.id,
                &index.to_string(),
            ]);
            (id, encode(&text))
        })
        .collect())
}

async fn prepare_git_worktree(
    root: &Path,
    base: &Path,
    slug: &str,
    allow_existing: bool,
    timeout: Duration,
) -> Result<PathBuf, String> {
    if slug.is_empty()
        || slug.len() > 128
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("invalid isolated worktree name".into());
    }
    let root = root
        .canonicalize()
        .map_err(|_| "approved repository root is unavailable".to_string())?;
    let base = if base.is_absolute() {
        base.to_path_buf()
    } else {
        root.join(base)
    };
    if !base.starts_with(&root)
        || base
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("worktree base must remain under the approved repository".into());
    }
    let path = base.join(slug);
    let branch = format!("agent/{slug}");
    let preparation = async {
        let top = git_output(&root, &["rev-parse", "--show-toplevel"]).await?;
        if PathBuf::from(top.trim())
            .canonicalize()
            .map_err(|_| "invalid Git root".to_string())?
            != root
        {
            return Err("approved root must be the selected Git repository".into());
        }
        if path.exists() && !allow_existing {
            return Err("existing checkout has no durable execution ownership; automatic adoption is refused".into());
        }
        if !path.exists() {
            if !git_output(
                &root,
                &[
                    "config",
                    "--local",
                    "--no-includes",
                    "--name-only",
                    "--get-regexp",
                    "^(filter\\.|include\\.|includeif\\.)",
                ],
            )
            .await?
            .trim()
            .is_empty()
            {
                return Err(
                    "repository checkout filters/includes require an approved preparation provider"
                        .into(),
                );
            }
            let mut parent = base.as_path();
            while !parent.exists() {
                parent = parent
                    .parent()
                    .ok_or_else(|| "worktree base has no approved existing ancestor".to_string())?;
            }
            if !parent
                .canonicalize()
                .map_err(|error| error.to_string())?
                .starts_with(&root)
            {
                return Err("worktree base escaped through an ancestor symlink".into());
            }
            tokio::fs::create_dir_all(&base)
                .await
                .map_err(|error| error.to_string())?;
            if !base
                .canonicalize()
                .map_err(|error| error.to_string())?
                .starts_with(&root)
            {
                return Err("worktree base escaped through a symlink".into());
            }
            git_output(
                &root,
                &[
                    "worktree",
                    "add",
                    "-b",
                    &branch,
                    path.to_str()
                        .ok_or_else(|| "worktree path is not UTF-8".to_string())?,
                ],
            )
            .await?;
        }
        let actual = git_output(&path, &["rev-parse", "--show-toplevel"]).await?;
        if !path
            .canonicalize()
            .map_err(|error| error.to_string())?
            .starts_with(&root)
        {
            return Err("checkout escaped the approved repository root".into());
        }
        if PathBuf::from(actual.trim())
            .canonicalize()
            .map_err(|error| error.to_string())?
            != path.canonicalize().map_err(|error| error.to_string())?
        {
            return Err("directory is not the expected isolated checkout".into());
        }
        if git_output(&path, &["symbolic-ref", "--short", "HEAD"])
            .await?
            .trim()
            != branch
        {
            return Err("checkout branch is not owned by this ticket".into());
        }
        let common = git_output(&root, &["rev-parse", "--git-common-dir"]).await?;
        let actual_common = git_output(&path, &["rev-parse", "--git-common-dir"]).await?;
        let resolve_common = |directory: &Path, value: &str| {
            let value = PathBuf::from(value.trim());
            if value.is_absolute() {
                value
            } else {
                directory.join(value)
            }
            .canonicalize()
            .map_err(|error| error.to_string())
        };
        if resolve_common(&root, &common)? != resolve_common(&path, &actual_common)? {
            return Err("checkout belongs to a different repository".into());
        }
        Ok(path.clone())
    };
    tokio::time::timeout(timeout, preparation)
        .await
        .map_err(|_| {
            "isolated preparation timed out; no dirty-directory fallback is permitted".to_string()
        })?
}

async fn git_output(directory: &Path, arguments: &[&str]) -> Result<String, String> {
    use tokio::io::AsyncReadExt;
    let mut command = tokio::process::Command::new("git");
    let disabled_hooks =
        std::env::temp_dir().join(format!("phoenix-no-hooks-{}", uuid::Uuid::new_v4()));
    command
        .current_dir(directory)
        .env_clear()
        .kill_on_drop(true)
        .arg("-c")
        .arg(format!("core.hooksPath={}", disabled_hooks.display()))
        .arg("-c")
        .arg("core.fsmonitor=false")
        .arg("-c")
        .arg("protocol.allow=never")
        .args(arguments)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for name in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "TEMP",
        "TMP",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|_| "Git preparation executable is unavailable".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Git stdout is unavailable".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "Git stderr is unavailable".to_string())?;
    let read = |pipe: Box<dyn tokio::io::AsyncRead + Unpin + Send>| async move {
        let mut bytes = Vec::new();
        pipe.take(64 * 1024 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "Git output could not be read".to_string())?;
        if bytes.len() > 64 * 1024 {
            return Err("Git output exceeded its hard bound".to_string());
        }
        Ok(bytes)
    };
    let (stdout, _, status) =
        tokio::try_join!(read(Box::new(stdout)), read(Box::new(stderr)), async {
            child
                .wait()
                .await
                .map_err(|_| "Git preparation wait failed".to_string())
        })?;
    if !status.success() {
        if arguments.first() == Some(&"config") && status.code() == Some(1) {
            return Ok(String::new());
        }
        return Err(
            "Git preparation failed; no completion or fallback directory is claimed".into(),
        );
    }
    String::from_utf8(stdout).map_err(|_| "Git returned non-UTF8 metadata".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_security::identity::{Principal, PrincipalKind, Role, UserId};
    use phoenix_superagent::router::{PanelAccessError, PanelAuthorizer};

    fn http_access(authentication: bool) -> HttpPanelAuthorizer {
        HttpPanelAuthorizer {
            policy: Arc::new(
                phoenix_api::auth::build_policy(&phoenix_config::Config::default()).unwrap(),
            ),
            account_authentication: authentication,
        }
    }

    fn request(
        principal: Principal,
        method: axum::http::Method,
        path: &str,
    ) -> axum::extract::Request {
        let mut request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .body(axum::body::Body::empty())
            .unwrap();
        request.extensions_mut().insert(principal);
        request
    }

    #[test]
    fn project_panel_checks_the_resolved_owner_and_never_maps_a_service_to_an_account() {
        let access = http_access(true);
        let alice = Principal::user(UserId::new(), "alice@example.invalid", [Role::Owner].into());
        let bob = Principal::user(UserId::new(), "bob@example.invalid", [Role::Owner].into());
        let scope = RuntimeScope {
            owner_id: alice.id.to_string(),
            project: "proj-one".into(),
            ..Default::default()
        };
        assert!(access
            .authorize(
                &request(alice, axum::http::Method::GET, "/overview"),
                &scope
            )
            .is_ok());
        assert!(matches!(
            access.authorize(&request(bob, axum::http::Method::GET, "/overview"), &scope),
            Err(PanelAccessError::Forbidden)
        ));
        assert!(matches!(
            access.authorize(
                &request(Principal::service(), axum::http::Method::GET, "/overview"),
                &scope
            ),
            Err(PanelAccessError::Forbidden)
        ));
        assert!(access
            .authorize(
                &request(
                    Principal::local_operator(),
                    axum::http::Method::GET,
                    "/overview"
                ),
                &RuntimeScope::default()
            )
            .is_ok());
    }

    #[test]
    fn approvals_require_human_sessions_and_viewers_cannot_mutate_work() {
        let access = http_access(true);
        let viewer = Principal::user(
            UserId::new(),
            "viewer@example.invalid",
            [Role::Viewer].into(),
        );
        let scope = RuntimeScope {
            owner_id: viewer.id.to_string(),
            ..Default::default()
        };
        assert!(access
            .authorize(
                &request(viewer.clone(), axum::http::Method::GET, "/overview"),
                &scope
            )
            .is_ok());
        assert!(matches!(
            access.authorize(
                &request(viewer, axum::http::Method::POST, "/tickets/t/abort"),
                &scope
            ),
            Err(PanelAccessError::Forbidden)
        ));
        let mut token =
            Principal::user(UserId::new(), "token@example.invalid", [Role::Owner].into());
        token.kind = PrincipalKind::PersonalAccessToken;
        let scope = RuntimeScope {
            owner_id: token.id.to_string(),
            ..Default::default()
        };
        assert!(matches!(
            access.authorize(
                &request(token, axum::http::Method::POST, "/tickets/t/approval"),
                &scope
            ),
            Err(PanelAccessError::Forbidden)
        ));
        assert!(matches!(
            access.authorize(
                &request(
                    Principal::service(),
                    axum::http::Method::POST,
                    "/tickets/t/approval"
                ),
                &RuntimeScope::default()
            ),
            Err(PanelAccessError::Forbidden)
        ));
    }

    #[test]
    fn missing_panel_identity_is_not_replaced_by_body_or_path_fields() {
        let request = axum::http::Request::builder()
            .uri("/projects/local/overview")
            .body(axum::body::Body::empty())
            .unwrap();
        assert!(matches!(
            http_access(false).authorize(&request, &RuntimeScope::default()),
            Err(PanelAccessError::Unauthenticated)
        ));
    }

    #[tokio::test]
    async fn multi_project_composition_uses_existing_project_owners_and_distinct_execution_roots() {
        let root = tempfile::tempdir().unwrap();
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_in_memory(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .unwrap();
        let projects = phoenix_projects::ProjectService::new(Arc::new(
            phoenix_projects::SurrealProjectStore::new(
                repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
            ),
        ));
        let canonical = projects
            .create_project(
                "local",
                "Existing project",
                "Preserve this project's constraints",
                None,
            )
            .await
            .unwrap();
        let mut config = phoenix_config::Config::default();
        config.security.workspace_roots = vec![root.path().into()];
        let mut settings = configured_superagent(&config).unwrap();
        settings.projects.insert(
            canonical.id.clone(),
            phoenix_superagent::config::ProjectConfig {
                root: root.path().into(),
                ..Default::default()
            },
        );
        let models = phoenix_models::ModelRouter::new(
            Vec::new(),
            phoenix_models::ModelRegistry::build(&[], &[]),
            None,
            None,
        );
        let composition = compose_superagent(&config, settings, &repositories, &models, &projects)
            .await
            .unwrap();
        assert_eq!(composition.executors.len(), 2);
        assert!(composition.executors[0]
            .repository
            .scope()
            .is_legacy_local());
        assert_eq!(
            composition.executors[1].repository.scope().project,
            canonical.id
        );
        assert_ne!(
            composition.executors[0].config.worktree_base_dir,
            composition.executors[1].config.worktree_base_dir
        );
        assert_eq!(
            composition.executors[1].config.prompt_sections["project"],
            "Preserve this project's constraints"
        );
        assert!(
            root.path().read_dir().unwrap().next().is_none(),
            "composition does not prepare Git or start execution"
        );
    }

    #[tokio::test]
    async fn missing_or_foreign_projects_fail_before_runtime_activation() {
        let root = tempfile::tempdir().unwrap();
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_in_memory(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .unwrap();
        let projects = phoenix_projects::ProjectService::new(Arc::new(
            phoenix_projects::SurrealProjectStore::new(
                repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
            ),
        ));
        let canonical = projects
            .create_project("local", "Existing project", "", None)
            .await
            .unwrap();
        let mut config = phoenix_config::Config::default();
        config.security.workspace_roots = vec![root.path().into()];
        let mut settings = configured_superagent(&config).unwrap();
        settings.projects.insert(
            canonical.id,
            phoenix_superagent::config::ProjectConfig {
                owner_id: "other-owner".into(),
                root: root.path().into(),
                ..Default::default()
            },
        );
        let models = phoenix_models::ModelRouter::new(
            Vec::new(),
            phoenix_models::ModelRegistry::build(&[], &[]),
            None,
            None,
        );
        assert!(
            compose_superagent(&config, settings, &repositories, &models, &projects)
                .await
                .is_err()
        );
    }

    #[test]
    fn long_worker_inputs_are_losslessly_split_with_stable_chunk_identities() {
        let input = phoenix_superagent::storage::repository::WorkerInputRecord {
            id: "input-one".into(),
            event: "human.follow_up".into(),
            text: "quote\"\\\n🤖".repeat(900),
            ..Default::default()
        };
        let chunks = input_chunks("ticket-one", &input).unwrap();
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|(_, body)| body.len() <= 3500));
        let reconstructed: String = chunks
            .iter()
            .map(|(_, body)| {
                serde_json::from_str::<Value>(body).unwrap()["text"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(reconstructed, input.text);
        assert_eq!(chunks, input_chunks("ticket-one", &input).unwrap());
        assert_ne!(
            chunks[0].0,
            input_chunks("ticket-two", &input).unwrap()[0].0
        );
    }
}
