use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use phoenix_core::RunId;
use tokio::sync::{watch, Semaphore};

use crate::budget::Budget;
use crate::config::SubagentsConfig;
use crate::error::{SubagentError, SubagentResult};
use crate::events::{EventSink, SubagentEvent};
use crate::executor::SubagentExecutor;
use crate::lineage::{Lineage, SharedLineageTracker};
use crate::planner::{Candidate, PlannedTask, SubagentPlanner};
use crate::preset::{BuiltInPresets, SubagentPresetProvider, SubagentPresetSpec};
use crate::recovery::{StoreRecovery, SubagentRecovery};
use crate::registry::TypedRegistry;
use crate::role::{narrow_toolsets, BuiltInRoles, RoleSpec, SpecialistRoleProvider};
use crate::spawn::{
    CancelFlag, ChildContext, ChildResult, ProgressReporter, ResolvedSpec, SpawnRequest,
};
use crate::state::SubagentState;
use crate::store::{StoredResult, SubagentRunRecord, SubagentRunStore};
use crate::strategy::{
    BatchStrategy, DelegateStrategy, DelegationStrategy, SpawnGate, SpawnStrategy, TransferStrategy,
};
use crate::verifier::{SubagentVerifier, VerifierChain, VerifyInput};
use crate::workflow::WorkflowRegistry;

/// Terminal state writes for cancel/close are retried inline before the
/// operation reports success: a transient store outage must not leave a live
/// record quietly holding its budget.
const STATE_SEAL_ATTEMPTS: usize = 3;
const STATE_SEAL_RETRY_DELAY: Duration = Duration::from_millis(25);

#[derive(Clone)]
pub struct ChildHandle {
    pub run_id: RunId,
    pub cancel: CancelFlag,
    done: watch::Receiver<Option<SubagentResult<ChildResult>>>,
}

impl std::fmt::Debug for ChildHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChildHandle")
            .field("run_id", &self.run_id)
            .field("settled", &self.is_settled())
            .finish()
    }
}

impl ChildHandle {
    pub fn is_settled(&self) -> bool {
        self.done.borrow().is_some()
    }

    pub async fn collect(mut self) -> SubagentResult<ChildResult> {
        loop {
            if let Some(outcome) = self.done.borrow().clone() {
                return outcome;
            }
            if self.done.changed().await.is_err() {
                return Err(SubagentError::Closing(
                    "the run's watch closed before a result was produced".into(),
                ));
            }
        }
    }
}

struct TaskEntry {
    cancel: CancelFlag,
    done: watch::Receiver<Option<SubagentResult<ChildResult>>>,
    join: tokio::task::JoinHandle<()>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RuntimeSnapshot {
    pub live_runs: usize,
    pub concurrency_limit: usize,
    pub closing: bool,
    pub presets: usize,
    pub roles: usize,
    pub strategies: usize,
    pub workflows: usize,
    pub planner: String,
    pub executor: String,
    pub verifiers: Vec<String>,
    pub recovery: String,
    pub collector: String,
}

#[async_trait::async_trait]
pub trait SubagentResultCollector: Send + Sync {
    fn collector_name(&self) -> &str;
    async fn collect(
        &self,
        store: &dyn SubagentRunStore,
        run_id: &RunId,
    ) -> SubagentResult<ChildResult>;
}

pub struct DurableResultCollector;

#[async_trait::async_trait]
impl SubagentResultCollector for DurableResultCollector {
    fn collector_name(&self) -> &str {
        "durable_result"
    }

    async fn collect(
        &self,
        store: &dyn SubagentRunStore,
        run_id: &RunId,
    ) -> SubagentResult<ChildResult> {
        let record = store
            .get(&run_id.to_string())
            .await?
            .ok_or_else(|| SubagentError::InvalidState(run_id.to_string(), "no such run".into()))?;
        match (record.state.has_result(), record.result) {
            (true, Some(stored)) => Ok(stored.to_result(&run_id.to_string())),
            (true, None) => Err(SubagentError::Store(format!(
                "run {} is completed but its result was not persisted",
                run_id
            ))),
            (false, _) => Err(SubagentError::InvalidState(
                run_id.to_string(),
                format!("the run is {} and has no result to collect", record.state),
            )),
        }
    }
}

pub struct SubagentRuntime {
    config: SubagentsConfig,
    store: Arc<dyn SubagentRunStore>,
    sink: Arc<dyn EventSink>,
    executor: RwLock<Arc<dyn SubagentExecutor>>,
    verifier: RwLock<Arc<VerifierChain>>,
    planner: RwLock<Arc<dyn SubagentPlanner>>,
    recovery: RwLock<Arc<dyn SubagentRecovery>>,
    collector: RwLock<Arc<dyn SubagentResultCollector>>,
    presets: TypedRegistry<SubagentPresetSpec>,
    roles: TypedRegistry<RoleSpec>,
    strategies: TypedRegistry<Box<dyn DelegationStrategy>>,
    workflow: Arc<WorkflowRegistry>,
    lineage: SharedLineageTracker,
    lifecycle_gate: tokio::sync::RwLock<()>,
    tasks: RwLock<BTreeMap<String, TaskEntry>>,
    permits: Arc<Semaphore>,
    closing: AtomicBool,
}

impl SubagentRuntime {
    pub fn new(
        config: SubagentsConfig,
        store: Arc<dyn SubagentRunStore>,
        sink: Arc<dyn EventSink>,
        executor: Arc<dyn SubagentExecutor>,
    ) -> SubagentResult<Arc<Self>> {
        config.validate()?;
        let workflow = crate::workflow::workflow_registry();
        for pattern in crate::advanced::SubagentMode::patterns(&config.advanced_modes) {
            workflow.register(Arc::from(pattern));
        }
        let runtime = Self {
            permits: Arc::new(Semaphore::new(config.max_concurrent_children)),
            presets: TypedRegistry::new("preset"),
            roles: TypedRegistry::new("role"),
            strategies: TypedRegistry::new("strategy"),
            workflow,
            verifier: RwLock::new(Arc::new(VerifierChain::empty())),
            planner: RwLock::new(Arc::new(crate::planner::KeywordPanelPlanner)),
            recovery: RwLock::new(Arc::new(StoreRecovery::new(store.clone()))),
            collector: RwLock::new(Arc::new(DurableResultCollector)),
            lineage: Arc::new(crate::lineage::LineageTracker::new()),
            lifecycle_gate: tokio::sync::RwLock::new(()),
            tasks: RwLock::new(BTreeMap::new()),
            closing: AtomicBool::new(false),
            config,
            store,
            sink,
            executor: RwLock::new(executor),
        };
        for preset in BuiltInPresets::all() {
            runtime.presets.register(Arc::new(preset));
        }
        for role in BuiltInRoles::all() {
            runtime.roles.register(Arc::new(role));
        }
        let builtins: Vec<Box<dyn DelegationStrategy>> = vec![
            Box::new(DelegateStrategy),
            Box::new(TransferStrategy),
            Box::new(SpawnStrategy),
            Box::new(BatchStrategy),
            Box::new(crate::workflow::WorkflowStrategy::new(
                runtime.workflow.clone(),
            )),
        ];
        for strategy in builtins {
            runtime.strategies.register(Arc::from(strategy));
        }
        Ok(Arc::new(runtime))
    }

    pub fn config(&self) -> &SubagentsConfig {
        &self.config
    }

    pub fn presets(&self) -> &TypedRegistry<SubagentPresetSpec> {
        &self.presets
    }

    pub fn roles(&self) -> &TypedRegistry<RoleSpec> {
        &self.roles
    }

    pub fn strategies(&self) -> &TypedRegistry<Box<dyn DelegationStrategy>> {
        &self.strategies
    }

    pub fn workflow_registry(&self) -> &Arc<WorkflowRegistry> {
        &self.workflow
    }

    pub fn install_presets(
        &self,
        provider: Arc<dyn SubagentPresetProvider>,
    ) -> SubagentResult<Vec<String>> {
        let mut installed = Vec::new();
        for preset in provider.presets() {
            installed.push(self.presets.register_plugin(Arc::new(preset))?);
        }
        Ok(installed)
    }

    pub fn install_roles(
        &self,
        provider: Arc<dyn SpecialistRoleProvider>,
    ) -> SubagentResult<Vec<String>> {
        let mut installed = Vec::new();
        for role in provider.roles() {
            installed.push(self.roles.register_plugin(Arc::new(role))?);
        }
        Ok(installed)
    }

    pub fn set_planner(&self, planner: Arc<dyn SubagentPlanner>) {
        *self
            .planner
            .write()
            .unwrap_or_else(|error| error.into_inner()) = planner;
    }

    pub fn replace_planner(&self, planner: Arc<dyn SubagentPlanner>) -> Arc<dyn SubagentPlanner> {
        std::mem::replace(
            &mut *self
                .planner
                .write()
                .unwrap_or_else(|error| error.into_inner()),
            planner,
        )
    }

    pub fn restore_planner_if_current(
        &self,
        expected: &Arc<dyn SubagentPlanner>,
        previous: Arc<dyn SubagentPlanner>,
    ) -> bool {
        let mut current = self
            .planner
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !Arc::ptr_eq(&current, expected) {
            return false;
        }
        *current = previous;
        true
    }

    pub fn replace_recovery(
        &self,
        recovery: Arc<dyn SubagentRecovery>,
    ) -> Arc<dyn SubagentRecovery> {
        std::mem::replace(
            &mut *self
                .recovery
                .write()
                .unwrap_or_else(|error| error.into_inner()),
            recovery,
        )
    }

    pub fn restore_recovery_if_current(
        &self,
        expected: &Arc<dyn SubagentRecovery>,
        previous: Arc<dyn SubagentRecovery>,
    ) -> bool {
        let mut current = self
            .recovery
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !Arc::ptr_eq(&current, expected) {
            return false;
        }
        *current = previous;
        true
    }

    pub fn recovery(&self) -> Arc<dyn SubagentRecovery> {
        self.recovery
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn replace_collector(
        &self,
        collector: Arc<dyn SubagentResultCollector>,
    ) -> Arc<dyn SubagentResultCollector> {
        std::mem::replace(
            &mut *self
                .collector
                .write()
                .unwrap_or_else(|error| error.into_inner()),
            collector,
        )
    }

    pub fn restore_collector_if_current(
        &self,
        expected: &Arc<dyn SubagentResultCollector>,
        previous: Arc<dyn SubagentResultCollector>,
    ) -> bool {
        let mut current = self
            .collector
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if Arc::ptr_eq(&current, expected) {
            *current = previous;
            true
        } else {
            false
        }
    }

    pub fn collector(&self) -> Arc<dyn SubagentResultCollector> {
        self.collector
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn replace_executor(
        &self,
        executor: Arc<dyn SubagentExecutor>,
    ) -> Arc<dyn SubagentExecutor> {
        std::mem::replace(
            &mut *self
                .executor
                .write()
                .unwrap_or_else(|error| error.into_inner()),
            executor,
        )
    }

    pub fn restore_executor_if_current(
        &self,
        expected: &Arc<dyn SubagentExecutor>,
        previous: Arc<dyn SubagentExecutor>,
    ) -> bool {
        let mut current = self
            .executor
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if Arc::ptr_eq(&current, expected) {
            *current = previous;
            true
        } else {
            false
        }
    }

    pub fn executor(&self) -> Arc<dyn SubagentExecutor> {
        self.executor
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn planner(&self) -> Arc<dyn SubagentPlanner> {
        self.planner
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn set_verifier(&self, verifier: VerifierChain) {
        *self
            .verifier
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Arc::new(verifier);
    }

    pub fn replace_verifier(&self, verifier: Arc<VerifierChain>) -> Arc<VerifierChain> {
        std::mem::replace(
            &mut *self
                .verifier
                .write()
                .unwrap_or_else(|error| error.into_inner()),
            verifier,
        )
    }

    pub fn restore_verifier_if_current(
        &self,
        expected: &Arc<VerifierChain>,
        previous: Arc<VerifierChain>,
    ) -> bool {
        let mut current = self
            .verifier
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !Arc::ptr_eq(&current, expected) {
            return false;
        }
        *current = previous;
        true
    }

    pub fn verifier(&self) -> Arc<VerifierChain> {
        self.verifier
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn sink(&self) -> Arc<dyn EventSink> {
        self.sink.clone()
    }

    pub fn store(&self) -> Arc<dyn SubagentRunStore> {
        self.store.clone()
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        RuntimeSnapshot {
            live_runs: self
                .tasks
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .len(),
            concurrency_limit: self.config.max_concurrent_children,
            closing: self.closing.load(Ordering::SeqCst),
            presets: self.presets.len(),
            roles: self.roles.len(),
            strategies: self.strategies.len(),
            workflows: self.workflow.len(),
            planner: self.planner().planner_name().to_string(),
            executor: self.executor().executor_name().to_string(),
            verifiers: self
                .verifier()
                .verifier_names()
                .into_iter()
                .map(str::to_string)
                .collect(),
            recovery: self.recovery().recovery_name().to_string(),
            collector: self.collector().collector_name().to_string(),
        }
    }

    pub async fn spawn(self: &Arc<Self>, request: SpawnRequest) -> SubagentResult<ChildHandle> {
        self.spawn_internal(None, request).await
    }

    pub async fn spawn_batch(
        self: &Arc<Self>,
        requests: Vec<SpawnRequest>,
    ) -> Vec<SubagentResult<ChildHandle>> {
        futures_util::future::join_all(requests.into_iter().map(|request| self.spawn(request)))
            .await
    }

    pub async fn spawn_planned(
        self: &Arc<Self>,
        tasks: Vec<PlannedTask>,
    ) -> SubagentResult<Vec<SubagentResult<ChildHandle>>> {
        let planner = self.planner();
        let candidates: Vec<Candidate> = self
            .presets
            .list()
            .iter()
            .map(|preset| Candidate {
                preset: preset.id.clone(),
                role: preset.role.clone(),
                domain: preset.description.clone(),
                strengths: preset.guidelines.clone(),
                priority: u8::from(preset.max_steps >= 100),
            })
            .collect();
        let assignments = planner.assign(&tasks, &candidates);
        let by_index: BTreeMap<usize, String> = assignments
            .iter()
            .filter_map(|assignment| {
                assignment
                    .preset
                    .clone()
                    .map(|preset| (assignment.index, preset))
            })
            .collect();

        let mut out = Vec::with_capacity(tasks.len());
        for task in tasks {
            match by_index.get(&task.index) {
                Some(preset) => {
                    let mut request = SpawnRequest::new(task.goal);
                    request.preset = Some(preset.clone());
                    request.role = task.requested_role.clone();
                    out.push(self.spawn(request).await);
                }
                None => out.push(Err(SubagentError::InvalidRequest(format!(
                    "task {}: the planner routed to nobody; name a preset or widen the task",
                    task.index
                )))),
            }
        }
        Ok(out)
    }

    async fn spawn_internal(
        self: &Arc<Self>,
        parent: Option<&ChildContext>,
        request: SpawnRequest,
    ) -> SubagentResult<ChildHandle> {
        let _start_guard = self.lifecycle_gate.read().await;
        if self.closing.load(Ordering::SeqCst) {
            return Err(SubagentError::Closing(
                "no new subagent may start while the runtime closes".into(),
            ));
        }
        request.validate()?;

        let preset = match &request.preset {
            Some(name) => Some(self.presets.require(name)?.as_ref().clone()),
            None => None,
        };
        let role = match &request.role {
            Some(name) => Some(self.roles.require(name)?.as_ref().clone()),
            None => None,
        };
        let strategy_name = request
            .strategy
            .clone()
            .unwrap_or_else(|| self.config.default_strategy.clone());
        let strategy = self.strategies.require(&strategy_name)?;

        let parent_toolsets: Vec<String> = parent
            .map(|parent| parent.spec.toolsets.clone())
            .unwrap_or_default();
        let toolsets = narrow_toolsets(&parent_toolsets, role.as_ref(), &request.toolsets);
        let soul = preset
            .as_ref()
            .map(|preset| preset.soul.clone())
            .filter(|soul| !soul.trim().is_empty())
            .unwrap_or_else(|| {
                role.as_ref()
                    .map(|role| role.prompt_focus.clone())
                    .unwrap_or_default()
            });
        let spec = ResolvedSpec {
            preset_id: preset.as_ref().map(|preset| preset.id.clone()),
            role_id: role.as_ref().map(|role| role.id.clone()),
            soul,
            guidelines: preset
                .as_ref()
                .map(|preset| preset.guidelines.clone())
                .unwrap_or_default(),
            toolsets,
            output_schema: request.output_schema.clone(),
        };

        let mut budget = Budget {
            max_steps: Some(self.config.default_max_steps),
            timeout_secs: Some(self.config.default_timeout_secs),
            max_concurrent_children: Some(self.config.max_concurrent_children as u32),
            max_depth: Some(self.config.max_lineage_depth),
            max_summary_chars: Some(24_000),
        };
        if let Some(preset) = &preset {
            budget = budget.intersect(&preset.resolved_budget());
        }
        budget = budget.narrow_to(&request.budget.as_budget())?;
        if let Some(parent) = parent {
            budget = parent.budget.intersect(&budget);
        }

        let run_id = RunId::new();
        let lineage = match parent {
            Some(parent) => {
                let lineage = Lineage::child(&parent.lineage, &run_id);
                lineage.may_spawn_child(budget.max_depth)?;
                lineage
            }
            None => Lineage::root(&run_id),
        };

        let permit = self.permits.clone().acquire_owned().await.map_err(|_| {
            SubagentError::Closing("the runtime's concurrency semaphore closed".into())
        })?;
        if self.closing.load(Ordering::SeqCst) {
            return Err(SubagentError::Closing(
                "no new subagent may start while the runtime closes".into(),
            ));
        }

        let owner = request
            .owner
            .clone()
            .or_else(|| parent.and_then(|parent| parent.request.owner.clone()))
            .unwrap_or_else(|| self.config.default_owner.clone());
        let mut record = SubagentRunRecord::new(
            &run_id,
            lineage.clone(),
            owner,
            request.goal.clone(),
            strategy.name().to_string(),
            budget.clone(),
        );
        record.context = request.context.clone();
        record.preset = spec.preset_id.clone();
        record.role = spec.role_id.clone();
        record.spawn_request = Some(request.clone());
        if let Some(group) = &request.group {
            record
                .metadata
                .insert("group".into(), serde_json::json!(group));
        }
        self.store.create(record).await.map_err(|error| {
            SubagentError::Store(format!("the run record could not be created: {error}"))
        })?;
        self.lineage.register(lineage.clone());
        if let Some(parent) = parent {
            self.lineage
                .attach_child(&parent.run_id.to_string(), &run_id.to_string());
        }
        self.emit(SubagentEvent::Created {
            run_id: run_id.to_string(),
            preset: spec.preset_id.clone(),
            role: spec.role_id.clone(),
            strategy: strategy.name().to_string(),
        })
        .await;
        self.advance(
            &run_id.to_string(),
            SubagentState::Created,
            SubagentState::Routed,
        )
        .await?;
        self.emit(SubagentEvent::Routed {
            run_id: run_id.to_string(),
            route: serde_json::json!({
                "strategy": strategy.name(),
                "preset": spec.preset_id,
                "role": spec.role_id,
            }),
        })
        .await;
        self.advance(
            &run_id.to_string(),
            SubagentState::Routed,
            SubagentState::Authorized,
        )
        .await?;
        self.emit(SubagentEvent::Authorized {
            run_id: run_id.to_string(),
        })
        .await;

        let (done_tx, done_rx) = watch::channel(None::<SubagentResult<ChildResult>>);
        let cancel = CancelFlag::new();
        let ctx = ChildContext {
            run_id,
            request,
            spec,
            budget,
            lineage,
            cancel: cancel.shared(),
            progress: ProgressReporter::new(run_id.to_string(), self.sink.clone()),
        };
        let join = self.run_task(ctx, strategy, done_tx, permit);
        self.tasks
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                run_id.to_string(),
                TaskEntry {
                    cancel: cancel.shared(),
                    done: done_rx.clone(),
                    join,
                },
            );
        drop(_start_guard);
        Ok(ChildHandle {
            run_id,
            cancel,
            done: done_rx,
        })
    }

    fn run_task(
        self: &Arc<Self>,
        ctx: ChildContext,
        strategy: Arc<Box<dyn DelegationStrategy>>,
        done: watch::Sender<Option<SubagentResult<ChildResult>>>,
        permit: tokio::sync::OwnedSemaphorePermit,
    ) -> tokio::task::JoinHandle<()> {
        let weak_self = Arc::downgrade(self);
        tokio::spawn(async move {
            let _permit = permit;
            let run_id = ctx.run_id.to_string();
            let runtime = match weak_self.upgrade() {
                Some(runtime) => runtime,
                None => {
                    let _ = done.send(Some(Err(SubagentError::Closing(
                        "the runtime was dropped before the run could execute".into(),
                    ))));
                    return;
                }
            };

            for (from, to) in [
                (SubagentState::Authorized, SubagentState::Ready),
                (SubagentState::Ready, SubagentState::Running),
            ] {
                if let Err(error) = runtime.advance(&run_id, from, to).await {
                    let _ = done.send(Some(Err(error)));
                    return;
                }
            }
            runtime
                .emit(SubagentEvent::Started {
                    run_id: run_id.clone(),
                })
                .await;

            let gate = RuntimeGate {
                runtime: runtime.clone(),
                parent: ctx.clone(),
            };
            let outcome = match ctx.budget.timeout_secs {
                Some(secs) if secs > 0 => {
                    let work = strategy.run(&gate, ctx.clone());
                    match tokio::time::timeout(Duration::from_secs(secs), work).await {
                        Ok(outcome) => outcome,
                        Err(_) => Err(SubagentError::ExecutionFailed {
                            run_id: run_id.clone(),
                            message: format!(
                                "the run exceeded its {secs}-second wall-clock budget"
                            ),
                        }),
                    }
                }
                _ => strategy.run(&gate, ctx.clone()).await,
            };
            if ctx.cancelled() {
                runtime.finish_cancelled(&ctx, done).await;
                return;
            }

            let mut result = match outcome {
                Ok(result) => result,
                Err(error) => {
                    runtime
                        .finish_failed(&ctx, error, SubagentState::Running, done)
                        .await;
                    return;
                }
            };

            let (clamped, truncated) = ctx.budget.clamp_summary(&result.answer);
            result.answer = clamped;
            result.truncated = truncated;
            result.group = ctx.request.group.clone();

            let verdict = {
                let verifier = runtime.verifier();
                if verifier.is_empty() {
                    None
                } else {
                    if let Err(error) = runtime
                        .advance(&run_id, SubagentState::Running, SubagentState::Verifying)
                        .await
                    {
                        runtime
                            .finish_failed(&ctx, error, SubagentState::Running, done)
                            .await;
                        return;
                    }
                    runtime
                        .emit(SubagentEvent::Verifying {
                            run_id: run_id.clone(),
                        })
                        .await;
                    // A verifier outage is not a rejection of the work. Turning
                    // it into `Verdict::refuse` fabricated a terminal failure
                    // from a transient error and hid the real cause.
                    let verdict = match verifier
                        .verify(&VerifyInput {
                            ctx: &ctx,
                            result: &result,
                        })
                        .await
                    {
                        Ok(verdict) => verdict,
                        Err(error) => {
                            runtime
                                .finish_failed(&ctx, error, SubagentState::Verifying, done)
                                .await;
                            return;
                        }
                    };
                    runtime
                        .emit(SubagentEvent::Verified {
                            run_id: run_id.clone(),
                            approved: verdict.approved,
                            score: verdict.score,
                            reasons: verdict.reasons.clone(),
                        })
                        .await;
                    if !verdict.approved {
                        runtime
                            .finish_failed(
                                &ctx,
                                SubagentError::VerificationRefused(
                                    run_id.clone(),
                                    verdict.reasons.join("; "),
                                ),
                                SubagentState::Verifying,
                                done,
                            )
                            .await;
                        return;
                    }
                    Some(verdict)
                }
            };

            if let Err(error) = runtime
                .store
                .complete(&run_id, StoredResult::from_result(&result), verdict)
                .await
            {
                runtime
                    .finish_failed(
                        &ctx,
                        SubagentError::Store(error.to_string()),
                        SubagentState::Running,
                        done,
                    )
                    .await;
                return;
            }
            runtime
                .emit(SubagentEvent::Completed {
                    run_id: run_id.clone(),
                    summary: result.answer.chars().take(400).collect(),
                })
                .await;
            let _ = done.send(Some(Ok(result)));
        })
    }

    async fn finish_failed(
        &self,
        ctx: &ChildContext,
        error: SubagentError,
        from: SubagentState,
        done: watch::Sender<Option<SubagentResult<ChildResult>>>,
    ) {
        let run_id = ctx.run_id.to_string();
        let class = error.failure_class();
        if let Err(transition_error) = self
            .advance_with_error(
                &run_id,
                from,
                SubagentState::Failed,
                Some(&error.to_string()),
            )
            .await
        {
            tracing::warn!(%run_id, %transition_error, "the failed transition could not be recorded");
        }
        self.emit(SubagentEvent::Failed {
            run_id,
            error: error.to_string(),
            class: class.to_string(),
        })
        .await;
        let _ = done.send(Some(Err(error)));
    }

    async fn finish_cancelled(
        &self,
        ctx: &ChildContext,
        done: watch::Sender<Option<SubagentResult<ChildResult>>>,
    ) {
        let run_id = ctx.run_id.to_string();
        let current = self
            .store
            .get(&run_id)
            .await
            .ok()
            .flatten()
            .map(|record| record.state)
            .unwrap_or(SubagentState::Running);
        if let Err(error) = self
            .advance_with_error(
                &run_id,
                current,
                SubagentState::Cancelled,
                Some("cancelled"),
            )
            .await
        {
            tracing::warn!(%run_id, %error, "the cancelled transition could not be recorded");
        }
        self.emit(SubagentEvent::Cancelled {
            run_id,
            by: "cancel".into(),
        })
        .await;
        let _ = done.send(Some(Err(SubagentError::Cancelled(ctx.run_id.to_string()))));
    }

    async fn advance(
        &self,
        run_id: &str,
        from: SubagentState,
        to: SubagentState,
    ) -> SubagentResult<()> {
        self.advance_with_error(run_id, from, to, None).await
    }

    async fn advance_with_error(
        &self,
        run_id: &str,
        from: SubagentState,
        to: SubagentState,
        error: Option<&str>,
    ) -> SubagentResult<()> {
        from.transition(to)?;
        self.store
            .transition(run_id, to, error)
            .await
            .map(|_| ())
            .map_err(|error| SubagentError::Store(error.to_string()))
    }

    /// Mark a run cancelled with a bounded, inline retry. Unlike the old
    /// fire-and-forget `tokio::spawn`, this write is visible to the caller of
    /// `cancel`/`close` before they report success.
    async fn seal_cancelled(&self, run_id: &str, by: &str) -> SubagentResult<()> {
        let mut last_error = None;
        for attempt in 0..STATE_SEAL_ATTEMPTS {
            match self.store.get(run_id).await {
                Ok(Some(record)) if !record.state.holds_budget() => return Ok(()),
                Ok(Some(_)) => {
                    match self
                        .store
                        .transition(run_id, SubagentState::Cancelled, Some("cancelled"))
                        .await
                    {
                        Ok(_) => {
                            self.emit(SubagentEvent::Cancelled {
                                run_id: run_id.to_string(),
                                by: by.to_string(),
                            })
                            .await;
                            return Ok(());
                        }
                        Err(error) => last_error = Some(error.to_string()),
                    }
                }
                Ok(None) => return Ok(()),
                Err(error) => last_error = Some(error.to_string()),
            }
            if attempt + 1 < STATE_SEAL_ATTEMPTS {
                tokio::time::sleep(STATE_SEAL_RETRY_DELAY).await;
            }
        }
        Err(SubagentError::Store(format!(
            "run {run_id} could not be marked cancelled after {STATE_SEAL_ATTEMPTS} tries: {}",
            last_error.unwrap_or_else(|| "unknown store error".into())
        )))
    }

    /// Seal history as closed. Returns whether this call performed the
    /// transition, so `close` keeps its (`sealed`) count honest.
    async fn seal_closed(&self, run_id: &str) -> SubagentResult<bool> {
        let mut last_error = None;
        for attempt in 0..STATE_SEAL_ATTEMPTS {
            match self.store.get(run_id).await {
                Ok(Some(record)) if record.state.is_terminal() => return Ok(false),
                Ok(Some(_)) => match self
                    .store
                    .transition(run_id, SubagentState::Closed, None)
                    .await
                {
                    Ok(_) => {
                        self.emit(SubagentEvent::Closed {
                            run_id: run_id.to_string(),
                        })
                        .await;
                        return Ok(true);
                    }
                    Err(error) => last_error = Some(error.to_string()),
                },
                Ok(None) => return Ok(false),
                Err(error) => last_error = Some(error.to_string()),
            }
            if attempt + 1 < STATE_SEAL_ATTEMPTS {
                tokio::time::sleep(STATE_SEAL_RETRY_DELAY).await;
            }
        }
        Err(SubagentError::Store(format!(
            "run {run_id} could not be closed after {STATE_SEAL_ATTEMPTS} tries: {}",
            last_error.unwrap_or_else(|| "unknown store error".into())
        )))
    }

    async fn emit(&self, event: SubagentEvent) {
        if let Err(error) = self.sink.append(event).await {
            tracing::warn!(%error, "a lifecycle event could not be journaled");
        }
    }

    pub async fn collect(&self, run_id: &RunId) -> SubagentResult<ChildResult> {
        let key = run_id.to_string();
        let receiver = {
            let tasks = self.tasks.read().unwrap_or_else(|error| error.into_inner());
            tasks.get(&key).map(|entry| entry.done.clone())
        };
        if let Some(mut done) = receiver {
            loop {
                if let Some(outcome) = done.borrow().clone() {
                    return outcome;
                }
                if done.changed().await.is_err() {
                    break;
                }
            }
        }
        self.collect_from_store(run_id).await
    }

    async fn collect_from_store(&self, run_id: &RunId) -> SubagentResult<ChildResult> {
        self.collector().collect(self.store.as_ref(), run_id).await
    }

    pub async fn collect_timeout(
        &self,
        run_id: &RunId,
        timeout: Duration,
    ) -> Option<SubagentResult<ChildResult>> {
        tokio::time::timeout(timeout, self.collect(run_id))
            .await
            .ok()
    }

    pub async fn wait_all(
        &self,
        handles: Vec<ChildHandle>,
    ) -> Vec<(RunId, SubagentResult<ChildResult>)> {
        let mut outcomes = Vec::with_capacity(handles.len());
        for handle in handles {
            let run_id = handle.run_id;
            outcomes.push((run_id, handle.collect().await));
        }
        outcomes
    }

    pub async fn list_live(&self) -> SubagentResult<Vec<SubagentRunRecord>> {
        self.store.list_live(1_000).await
    }

    pub async fn list_children(
        &self,
        parent: &RunId,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        self.store.list_children(&parent.to_string(), limit).await
    }

    pub async fn list_children_of(
        &self,
        parent: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        self.store.list_children(parent, limit).await
    }

    pub async fn list_by_owner(
        &self,
        owner: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        self.store.list_by_owner(owner, limit).await
    }

    pub async fn cancel(&self, run_id: &str) -> bool {
        let entry = self
            .tasks
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .remove(run_id);
        let Some(entry) = entry else {
            return false;
        };
        entry.cancel.cancel();
        entry.join.abort();
        // The state write is part of the operation, not a background nicety.
        // A dead store makes cancel return false (and log loudly), never a
        // success with a live record still holding budget.
        match self.seal_cancelled(run_id, "cancel").await {
            Ok(()) => true,
            Err(error) => {
                tracing::error!(%run_id, %error,
                    "cancel refused to report success: the run could not be sealed in the store");
                false
            }
        }
    }

    pub async fn cancel_cascade(&self, run_id: &str) -> usize {
        let mut cancelled = usize::from(self.cancel(run_id).await);
        for descendant in self.lineage.descendants(run_id) {
            cancelled += usize::from(self.cancel(&descendant).await);
        }
        cancelled
    }

    pub async fn resume(self: &Arc<Self>, run_id: &RunId) -> SubagentResult<ChildHandle> {
        if self.closing.load(Ordering::SeqCst) {
            return Err(SubagentError::Closing(
                "no run may resume while the runtime closes".into(),
            ));
        }
        let record =
            self.store.get(&run_id.to_string()).await?.ok_or_else(|| {
                SubagentError::InvalidState(run_id.to_string(), "no such run".into())
            })?;
        if !record.state.is_resumable() {
            return Err(SubagentError::InvalidState(
                run_id.to_string(),
                format!("a {} run cannot resume", record.state),
            ));
        }
        let request = record.spawn_request.clone().ok_or_else(|| {
            SubagentError::InvalidState(
                run_id.to_string(),
                "the run's original request was not recorded, so it cannot replay".into(),
            )
        })?;
        self.store.record_resume(&run_id.to_string()).await?;
        self.emit(SubagentEvent::Resumed {
            run_id: run_id.to_string(),
        })
        .await;
        self.spawn(request).await
    }

    pub async fn recover(self: &Arc<Self>) -> SubagentResult<usize> {
        let recovery = self.recovery();
        let mut requeued = 0;
        for entry in recovery.survey().await? {
            if !entry.requeue {
                continue;
            }
            let record = match self.store.get(&entry.run_id).await {
                Ok(Some(record)) => record,
                _ => continue,
            };
            let Some(request) = record.spawn_request.clone() else {
                tracing::warn!(run_id = %entry.run_id, "an interrupted run has no recorded request; it cannot requeue");
                continue;
            };
            match self.spawn(request).await {
                Ok(handle) => {
                    requeued += 1;
                    // A requeue starts a NEW run id. Unless the interrupted
                    // record is closed here it stays in a live state forever,
                    // holds its budget and is requeued again on every restart.
                    let detail = format!("interrupted; requeued as {}", handle.run_id);
                    if let Err(error) = self
                        .store
                        .transition(&entry.run_id, SubagentState::Cancelled, Some(&detail))
                        .await
                    {
                        tracing::warn!(run_id = %entry.run_id, %error,
                            "an interrupted run could not be marked cancelled after requeue");
                    } else if let Err(error) = self
                        .store
                        .transition(&entry.run_id, SubagentState::Closed, None)
                        .await
                    {
                        tracing::warn!(run_id = %entry.run_id, %error,
                            "a requeued interrupted run could not be closed");
                    }
                }
                Err(error) => {
                    tracing::warn!(run_id = %entry.run_id, %error, "an interrupted run could not requeue");
                }
            }
        }
        Ok(requeued)
    }

    pub async fn close(&self, drain: bool) -> SubagentResult<usize> {
        self.closing.store(true, Ordering::SeqCst);
        self.permits.close();
        drop(self.lifecycle_gate.write().await);
        let mut sealed = 0;

        if drain {
            let deadline =
                tokio::time::Instant::now() + Duration::from_secs(self.config.close_drain_secs);
            while tokio::time::Instant::now() < deadline {
                let live = self
                    .tasks
                    .read()
                    .unwrap_or_else(|error| error.into_inner())
                    .len();
                if live == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }

        let taken = {
            let mut tasks = self
                .tasks
                .write()
                .unwrap_or_else(|error| error.into_inner());
            std::mem::take(&mut *tasks)
        };
        let live_ids: Vec<String> = taken
            .into_iter()
            .map(|(id, entry)| {
                entry.cancel.cancel();
                entry.join.abort();
                id
            })
            .collect();
        let mut seal_errors: Vec<String> = Vec::new();
        for id in &live_ids {
            if let Err(error) = self.seal_cancelled(id, "close").await {
                seal_errors.push(error.to_string());
            }
            match self.seal_closed(id).await {
                Ok(transitioned) => sealed += usize::from(transitioned),
                Err(error) => seal_errors.push(error.to_string()),
            }
        }
        if !seal_errors.is_empty() {
            return Err(SubagentError::Store(format!(
                "close could not seal {} live run(s): {}",
                seal_errors.len(),
                seal_errors.join("; ")
            )));
        }
        Ok(sealed)
    }

    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }
}

impl Drop for SubagentRuntime {
    fn drop(&mut self) {
        let taken = self
            .tasks
            .write()
            .map(|mut tasks| std::mem::take(&mut *tasks))
            .unwrap_or_default();
        for (_, entry) in taken {
            entry.cancel.cancel();
            entry.join.abort();
        }
    }
}

struct RuntimeGate {
    runtime: Arc<SubagentRuntime>,
    parent: ChildContext,
}

#[async_trait::async_trait]
impl SpawnGate for RuntimeGate {
    async fn run_executor(&self, mut ctx: ChildContext) -> SubagentResult<ChildResult> {
        if let Some(value) = self.parent.request.parameters.get("worktree") {
            ctx.request
                .metadata
                .insert("worktree".into(), value.clone());
        }
        self.runtime.executor().execute(ctx).await
    }

    async fn spawn_child(
        &self,
        parent: &ChildContext,
        request: SpawnRequest,
    ) -> SubagentResult<ChildResult> {
        let handle = self.runtime.spawn_internal(Some(parent), request).await?;
        handle.collect().await
    }
}

pub fn builtin_strategy_names() -> BTreeSet<String> {
    BTreeSet::from([
        "delegate".to_string(),
        "transfer".to_string(),
        "spawn".to_string(),
        "batch".to_string(),
        "workflow".to_string(),
    ])
}

#[cfg(test)]
pub(crate) mod test_support {

    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use crate::budget::Budget;
    use crate::error::SubagentResult;
    use crate::events::InMemoryEventSink;
    use crate::executor::SubagentExecutor;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ChildContext, ProgressReporter, ResolvedSpec, SpawnRequest};
    use crate::ChildResult;
    use phoenix_core::RunId;

    pub(crate) fn child_context(
        goal: &str,
        parameters: Vec<(&str, serde_json::Value)>,
        event_capacity: usize,
    ) -> ChildContext {
        let run_id = RunId::new();
        let mut request = SpawnRequest::new(goal);
        for (key, value) in parameters {
            request.parameters.insert(key.into(), value);
        }
        ChildContext {
            run_id,
            request,
            spec: ResolvedSpec {
                preset_id: None,
                role_id: None,
                soul: String::new(),
                guidelines: Vec::new(),
                toolsets: Vec::new(),
                output_schema: None,
            },
            budget: Budget::default(),
            lineage: Lineage::root(&run_id),
            cancel: CancelFlag::new(),
            progress: ProgressReporter::new(
                run_id.to_string(),
                Arc::new(InMemoryEventSink::new(event_capacity)),
            ),
        }
    }

    pub struct ScriptedExecutor {
        pub answers: Mutex<Vec<String>>,
        pub calls: Mutex<usize>,
        pub delay_ms: u64,
    }

    impl ScriptedExecutor {
        pub fn new(answers: Vec<String>, delay_ms: u64) -> Self {
            Self {
                answers: Mutex::new(answers),
                calls: Mutex::new(0),
                delay_ms,
            }
        }
    }

    #[async_trait]
    impl SubagentExecutor for ScriptedExecutor {
        async fn execute(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
            *self.calls.lock().unwrap() += 1;
            if self.delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
            }
            let answer = self
                .answers
                .lock()
                .unwrap()
                .pop()
                .unwrap_or_else(|| format!("done: {}", ctx.request.goal));
            let mut result = ChildResult::simple(&ctx.run_id, answer);
            result.structured = Some(serde_json::json!({ "goal": ctx.request.goal }));
            Ok(result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::InMemoryEventSink;
    use crate::executor::ClosureExecutor;
    use crate::store::{InMemorySubagentStore, SubagentRunStore};
    use crate::verifier::{EvidenceVerifier, OutputSchemaVerifier};

    fn runtime(max_children: usize) -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig {
                max_concurrent_children: max_children,
                ..SubagentsConfig::default()
            },
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap()
    }

    async fn wait_for_store_state(
        runtime: &SubagentRuntime,
        run_id: &str,
        wanted: SubagentState,
        tries: usize,
    ) -> bool {
        for _ in 0..tries {
            if let Ok(Some(record)) = runtime.store().get(run_id).await {
                if record.state == wanted {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    #[tokio::test]
    async fn a_spawn_walks_created_to_completed_and_collects() {
        let runtime = runtime(4);
        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.presets, 7);
        assert_eq!(snapshot.roles, 7);
        assert_eq!(snapshot.strategies, 5);

        let handle = runtime
            .spawn(SpawnRequest::new("find the leak").with_preset("deep-research"))
            .await
            .expect("a valid spawn");
        assert!(!handle.is_settled());
        let result = handle.collect().await.expect("the child completes");
        assert_eq!(result.answer, "done: find the leak");

        let journal = runtime.sink().list(&result.run_id).await.unwrap();
        let kinds: Vec<&str> = journal.iter().map(|entry| entry.event.kind()).collect();
        for expected in ["created", "routed", "authorized", "started", "completed"] {
            assert!(kinds.contains(&expected), "{kinds:?} misses {expected}");
        }
    }

    #[tokio::test]
    async fn an_unknown_preset_fails_closed_and_names_the_fix() {
        let runtime = runtime(4);
        let error = runtime
            .spawn(SpawnRequest::new("x").with_preset("does-not-exist"))
            .await
            .expect_err("fail closed");
        match error {
            SubagentError::NotRegistered { kind, name, .. } => {
                assert_eq!(kind, "preset");
                assert_eq!(name, "does-not-exist");
            }
            other => panic!("expected NotRegistered, got {other}"),
        }
    }

    #[tokio::test]
    async fn collect_by_id_works_for_live_and_finished_runs() {
        let runtime = runtime(4);
        let handle = runtime.spawn(SpawnRequest::new("goal a")).await.unwrap();
        let run_id = handle.run_id;
        let result = runtime.collect(&run_id).await.unwrap();
        assert_eq!(result.run_id, run_id.to_string());

        let again = runtime.collect(&run_id).await.unwrap();
        assert_eq!(again.answer, result.answer);

        let unknown = runtime
            .collect_timeout(&RunId::new(), Duration::from_millis(50))
            .await;
        assert!(matches!(
            unknown,
            Some(Err(SubagentError::InvalidState(_, _)))
        ));
    }

    #[tokio::test]
    async fn every_batch_slot_keeps_its_order_and_its_own_outcome() {
        let slow = SubagentRuntime::new(
            SubagentsConfig {
                max_concurrent_children: 2,
                ..SubagentsConfig::default()
            },
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 50)),
        )
        .unwrap();

        let handles = slow
            .spawn_batch(vec![
                SpawnRequest::new("one"),
                SpawnRequest::new("two"),
                SpawnRequest::new("three"),
            ])
            .await;
        assert_eq!(handles.len(), 3, "every slot is answered in order");

        let outcomes = slow
            .wait_all(handles.into_iter().collect::<Result<Vec<_>, _>>().unwrap())
            .await;
        assert_eq!(outcomes.len(), 3);
        for (position, (_, outcome)) in outcomes.iter().enumerate() {
            let answer = outcome.as_ref().unwrap().answer.clone();
            assert!(answer.ends_with(&["one", "two", "three"][position]));
        }
    }

    #[tokio::test]
    async fn closing_rejects_a_queued_start_before_it_creates_a_run_record() {
        let store = Arc::new(InMemorySubagentStore::new());
        let runtime = SubagentRuntime::new(
            SubagentsConfig {
                max_concurrent_children: 1,
                ..SubagentsConfig::default()
            },
            store.clone(),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 5_000)),
        )
        .unwrap();

        let _running = runtime
            .spawn(SpawnRequest::new("running child"))
            .await
            .unwrap();
        let queued_runtime = runtime.clone();
        let queued = tokio::spawn(async move {
            queued_runtime
                .spawn(SpawnRequest::new("must not be persisted"))
                .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;

        runtime.close(false).await.unwrap();
        let queued = queued.await.unwrap();
        assert!(matches!(queued, Err(SubagentError::Closing(_))));

        let records = store.list_by_owner("default", 10).await.unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].goal, "running child");
    }

    #[tokio::test]
    async fn cancellation_sets_the_flag_and_the_record_ends_cancelled() {
        let runtime = SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 5_000)),
        )
        .unwrap();
        let handle = runtime.spawn(SpawnRequest::new("long work")).await.unwrap();
        let run_id = handle.run_id.to_string();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(runtime.cancel(&run_id).await, "the live run was cancelled");
        let outcome = handle.collect().await;
        assert!(outcome.is_err(), "the cancelled run produces no result");

        assert!(
            wait_for_store_state(&runtime, &run_id, SubagentState::Cancelled, 50).await,
            "the store records the cancellation"
        );
    }

    #[tokio::test]
    async fn resume_replays_a_completed_run_and_bumps_attempts() {
        let runtime = runtime(4);
        let handle = runtime.spawn(SpawnRequest::new("replay me")).await.unwrap();
        let original = handle.run_id;
        let _ = handle.collect().await.unwrap();

        let resumed = runtime
            .resume(&original)
            .await
            .expect("completed is resumable");
        let replay = resumed.collect().await.unwrap();
        assert_eq!(replay.answer, "done: replay me");

        let record = runtime
            .store()
            .get(&original.to_string())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.attempts, 2, "the resume bumped the attempt count");

        let _ = runtime
            .store()
            .transition(&original.to_string(), SubagentState::Closed, None)
            .await;
        let error = runtime
            .resume(&original)
            .await
            .expect_err("closed history is immutable");
        assert!(error.to_string().contains("cannot resume"), "{error}");
    }

    #[tokio::test]
    async fn a_strategy_composes_children_under_the_parent_lineage() {
        let runtime = runtime(8);
        let mut request = SpawnRequest::new("orchestrate the work").via("spawn");
        request.parameters.insert(
            "subgoals".into(),
            serde_json::json!(["step one", "step two"]),
        );
        let handle = runtime.spawn(request).await.unwrap();
        let parent_id = handle.run_id;
        let result = handle.collect().await.unwrap();
        assert!(result.answer.contains("step one: done: step one"));
        assert!(result.answer.contains("step two: done: step two"));

        let children = runtime.list_children(&parent_id, 10).await.unwrap();
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].lineage.depth, 1);
        assert_eq!(children[0].lineage.root_run_id, parent_id.to_string());
    }

    #[tokio::test]
    async fn the_batch_strategy_fans_out_and_reports_per_task() {
        let runtime = runtime(8);
        let mut request = SpawnRequest::new("fan out").via("batch");
        request.parameters.insert(
            "tasks".into(),
            serde_json::json!([{"goal": "a"}, {"goal": "b"}]),
        );
        let handle = runtime.spawn(request).await.unwrap();
        let result = handle.collect().await.unwrap();
        let report = result.route_report.unwrap();
        assert_eq!(report["tasks"], 2);
        assert_eq!(report["failures"], 0);
    }

    #[tokio::test]
    async fn verification_refusal_fails_the_run_with_the_verdict() {
        let verified = SubagentRuntime::new(
            SubagentsConfig {
                verify_results: true,
                ..SubagentsConfig::default()
            },
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(
                vec!["I cannot answer that.".into()],
                0,
            )),
        )
        .unwrap();
        let mut chain = VerifierChain::empty();
        chain.push(Box::new(EvidenceVerifier::lenient()));
        verified.set_verifier(chain);

        let handle = verified
            .spawn(SpawnRequest::new("impossible"))
            .await
            .unwrap();
        let error = handle
            .collect()
            .await
            .expect_err("a bare refusal fails verification");
        assert!(
            matches!(error, SubagentError::VerificationRefused(_, _)),
            "{error}"
        );
    }

    struct FailingVerifier;

    #[async_trait::async_trait]
    impl crate::verifier::SubagentVerifier for FailingVerifier {
        async fn verify(
            &self,
            _input: &VerifyInput<'_>,
        ) -> SubagentResult<crate::verifier::Verdict> {
            Err(SubagentError::Store("verifier backend is down".into()))
        }

        fn verifier_name(&self) -> &str {
            "failing"
        }
    }

    #[tokio::test]
    async fn a_verifier_outage_is_not_fabricated_as_a_rejection() {
        let executor = ClosureExecutor::new("answer", |ctx: ChildContext| {
            Box::pin(async move {
                Ok(ChildResult::simple(
                    &ctx.run_id,
                    "the work was actually completed with evidence",
                ))
            })
        });
        let runtime = SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(executor),
        )
        .unwrap();
        let mut chain = VerifierChain::empty();
        chain.push(Box::new(FailingVerifier));
        runtime.set_verifier(chain);
        let handle = runtime.spawn(SpawnRequest::new("verify me")).await.unwrap();
        let error = handle
            .collect()
            .await
            .expect_err("a verifier outage must fail the run honestly");
        assert!(
            matches!(error, SubagentError::Store(_)),
            "the real cause must surface, not a fabricated verification refusal: {error}"
        );
    }

    #[tokio::test]
    async fn schema_verification_promotes_valid_structured_output() {
        let executor = ClosureExecutor::new("structured", |ctx: ChildContext| {
            Box::pin(async move {
                let mut result = ChildResult::simple(&ctx.run_id, "see structured");
                result.structured = Some(serde_json::json!({ "answer": "leak in parser.rs" }));
                Ok(result)
            })
        });
        let verified = SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(executor),
        )
        .unwrap();
        let mut chain = VerifierChain::empty();
        chain.push(Box::new(OutputSchemaVerifier));
        verified.set_verifier(chain);

        let schema = serde_json::json!({
            "type": "object",
            "required": ["answer"],
            "properties": {"answer": {"type": "string"}}
        });
        let handle = verified
            .spawn(SpawnRequest::new("structured please").with_output_schema(schema))
            .await
            .unwrap();
        let result = handle.collect().await.unwrap();
        assert!(result.structured.is_some());
    }

    #[tokio::test]
    async fn close_cancels_live_runs_and_seals_history() {
        let runtime = SubagentRuntime::new(
            SubagentsConfig {
                close_drain_secs: 1,
                ..SubagentsConfig::default()
            },
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 5_000)),
        )
        .unwrap();
        let handle = runtime
            .spawn(SpawnRequest::new("never finishes"))
            .await
            .unwrap();
        let run_id = handle.run_id.to_string();
        tokio::time::sleep(Duration::from_millis(50)).await;

        let sealed = runtime.close(true).await.unwrap();
        assert_eq!(sealed, 1, "the one live run was sealed");
        assert!(runtime.is_closing());

        let error = runtime
            .spawn(SpawnRequest::new("too late"))
            .await
            .expect_err("a closing runtime refuses new work");
        assert!(error.to_string().contains("closing"), "{error}");

        let record = runtime.store().get(&run_id).await.unwrap().unwrap();
        assert_eq!(record.state, SubagentState::Closed);
    }

    #[tokio::test]
    async fn recovery_requeues_interrupted_roots() {
        let store = Arc::new(InMemorySubagentStore::new());
        let original_id = RunId::new();
        let mut record = SubagentRunRecord::new(
            &original_id,
            Lineage::root(&original_id),
            "default",
            "interrupted work",
            "delegate",
            Budget::default(),
        );
        record.state = SubagentState::Running;
        record.spawn_request = Some(SpawnRequest::new("interrupted work"));
        store.create(record).await.unwrap();

        let runtime = SubagentRuntime::new(
            SubagentsConfig::default(),
            store.clone(),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap();
        let requeued = runtime.recover().await.unwrap();
        assert_eq!(requeued, 1, "the interrupted root was requeued");
        let original = store
            .get(&original_id.to_string())
            .await
            .unwrap()
            .expect("the interrupted run must remain in the journal");
        assert_eq!(
            original.state,
            SubagentState::Closed,
            "a requeued run must not stay live and be requeued again on the next restart"
        );
    }

    #[tokio::test]
    async fn planned_spawns_use_the_planner_and_refuse_unmatched_tasks() {
        let runtime = runtime(4);
        let tasks = vec![
            PlannedTask {
                index: 0,
                goal: "Research the evidence about citations".into(),
                requested_preset: None,
                requested_role: None,
            },
            PlannedTask {
                index: 1,
                goal: "Quux the frobnicator".into(),
                requested_preset: None,
                requested_role: None,
            },
        ];
        let outcomes = runtime.spawn_planned(tasks).await.unwrap();
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes[0].is_ok(), "the research task matched a preset");
        let error = outcomes[1].as_ref().expect_err("no specialist matched");
        assert!(error.to_string().contains("routed to nobody"), "{error}");
    }

    #[tokio::test]
    async fn contributed_presets_join_and_leave_the_registry() {
        let runtime = runtime(4);
        let spec = Arc::new(crate::preset::SubagentPresetSpec::new(
            "extra",
            "extra",
            "A contributed preset.",
            "general",
            "You are extra.",
            vec![],
            10,
        ));
        runtime.presets().register_plugin(spec.clone()).unwrap();
        assert!(runtime.presets().get("extra").is_some());

        let duplicate = Arc::new(crate::preset::SubagentPresetSpec::new(
            "extra",
            "extra",
            "A contributed preset.",
            "general",
            "You are extra.",
            vec![],
            10,
        ));
        assert!(runtime.presets().register_plugin(duplicate).is_err());

        assert!(runtime.presets().unregister_plugin("extra", &spec));
        assert!(runtime.presets().get("extra").is_none());
    }

    #[tokio::test]
    async fn cancel_cascade_reaches_live_descendants() {
        let runtime = SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 2_000)),
        )
        .unwrap();
        let mut parent_request = SpawnRequest::new("parent").via("spawn");
        parent_request
            .parameters
            .insert("subgoals".into(), serde_json::json!(["child one"]));
        let handle = runtime.spawn(parent_request).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;

        let cancelled = runtime.cancel_cascade(&handle.run_id.to_string()).await;
        assert!(cancelled >= 1, "the cascade cancelled at least the parent");
        let _ = handle.collect().await;
    }

    #[tokio::test]
    async fn budget_widening_is_refused_at_spawn() {
        let runtime = runtime(4);
        let mut request = SpawnRequest::new("greedy");
        request.budget.max_steps = Some(100_000);
        let error = runtime
            .spawn(request)
            .await
            .expect_err("the default budget caps steps");
        assert!(
            error.to_string().contains("exceeds the parent budget"),
            "{error}"
        );
    }

    /// A store whose `transition` fails a controlled number of times, so the
    /// cancel/close retry path can be exercised deterministically.
    struct FlakyStore {
        inner: Arc<InMemorySubagentStore>,
        failures: std::sync::Mutex<usize>,
    }

    impl FlakyStore {
        fn new() -> Self {
            Self {
                inner: Arc::new(InMemorySubagentStore::new()),
                failures: std::sync::Mutex::new(0),
            }
        }
    }

    #[async_trait::async_trait]
    impl SubagentRunStore for FlakyStore {
        async fn create(&self, record: SubagentRunRecord) -> SubagentResult<()> {
            self.inner.create(record).await
        }
        async fn transition(
            &self,
            run_id: &str,
            next: SubagentState,
            error: Option<&str>,
        ) -> SubagentResult<SubagentRunRecord> {
            {
                let mut failures = self.failures.lock().unwrap_or_else(|e| e.into_inner());
                if *failures > 0 {
                    *failures -= 1;
                    return Err(SubagentError::Store("the store is temporarily down".into()));
                }
            }
            self.inner.transition(run_id, next, error).await
        }
        async fn complete(
            &self,
            run_id: &str,
            result: StoredResult,
            verdict: Option<crate::verifier::Verdict>,
        ) -> SubagentResult<SubagentRunRecord> {
            self.inner.complete(run_id, result, verdict).await
        }
        async fn get(&self, run_id: &str) -> SubagentResult<Option<SubagentRunRecord>> {
            self.inner.get(run_id).await
        }
        async fn list_children(
            &self,
            parent_run_id: &str,
            limit: usize,
        ) -> SubagentResult<Vec<SubagentRunRecord>> {
            self.inner.list_children(parent_run_id, limit).await
        }
        async fn list_live(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>> {
            self.inner.list_live(limit).await
        }
        async fn list_resumable(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>> {
            self.inner.list_resumable(limit).await
        }
        async fn list_by_owner(
            &self,
            owner: &str,
            limit: usize,
        ) -> SubagentResult<Vec<SubagentRunRecord>> {
            self.inner.list_by_owner(owner, limit).await
        }
        async fn count_live(&self) -> SubagentResult<usize> {
            self.inner.count_live().await
        }
        async fn record_resume(&self, run_id: &str) -> SubagentResult<SubagentRunRecord> {
            self.inner.record_resume(run_id).await
        }
        async fn merge_metadata(
            &self,
            run_id: &str,
            metadata: BTreeMap<String, serde_json::Value>,
        ) -> SubagentResult<SubagentRunRecord> {
            self.inner.merge_metadata(run_id, metadata).await
        }
        fn scoped_to(&self, owner: &str) -> Arc<dyn SubagentRunStore> {
            self.inner.scoped_to(owner)
        }
    }

    fn flaky_runtime(store: Arc<FlakyStore>) -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig {
                close_drain_secs: 0,
                ..SubagentsConfig::default()
            },
            store,
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 5_000)),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn cancel_seals_the_store_before_reporting_success() {
        let runtime = runtime(4);
        let handle = runtime
            .spawn(SpawnRequest::new("seal before returning"))
            .await
            .unwrap();
        let run_id = handle.run_id.to_string();
        // No polling/sleep: cancel must have made the state visible itself.
        assert!(runtime.cancel(&run_id).await);
        let record = runtime.store().get(&run_id).await.unwrap().unwrap();
        assert_eq!(record.state, SubagentState::Cancelled);
        assert!(!record.state.holds_budget());
    }

    #[tokio::test]
    async fn cancel_retries_a_transient_store_failure() {
        let store = Arc::new(FlakyStore::new());
        let runtime = flaky_runtime(store.clone());
        let handle = runtime.spawn(SpawnRequest::new("retry me")).await.unwrap();
        let run_id = handle.run_id.to_string();
        *store.failures.lock().unwrap() = STATE_SEAL_ATTEMPTS - 1;
        assert!(
            runtime.cancel(&run_id).await,
            "a transient write failure is retried inline"
        );
        assert_eq!(
            store.get(&run_id).await.unwrap().unwrap().state,
            SubagentState::Cancelled
        );
    }

    #[tokio::test]
    async fn cancel_fails_loudly_when_the_store_cannot_seal() {
        let store = Arc::new(FlakyStore::new());
        let runtime = flaky_runtime(store.clone());
        let handle = runtime
            .spawn(SpawnRequest::new("dead store"))
            .await
            .unwrap();
        let run_id = handle.run_id.to_string();
        *store.failures.lock().unwrap() = usize::MAX;
        assert!(
            !runtime.cancel(&run_id).await,
            "a dead store must not look like a successful cancel"
        );
        assert!(
            store
                .get(&run_id)
                .await
                .unwrap()
                .unwrap()
                .state
                .holds_budget(),
            "no live record may be reported as cancelled"
        );
    }

    #[tokio::test]
    async fn close_fails_loudly_when_live_runs_cannot_be_sealed() {
        let store = Arc::new(FlakyStore::new());
        let runtime = flaky_runtime(store.clone());
        let handle = runtime
            .spawn(SpawnRequest::new("unsealable"))
            .await
            .unwrap();
        let run_id = handle.run_id.to_string();
        *store.failures.lock().unwrap() = usize::MAX;
        let error = runtime
            .close(false)
            .await
            .expect_err("close must fail loudly");
        assert!(error.to_string().contains("could not seal"), "{error}");
        assert!(store
            .get(&run_id)
            .await
            .unwrap()
            .unwrap()
            .state
            .holds_budget());
    }
}
