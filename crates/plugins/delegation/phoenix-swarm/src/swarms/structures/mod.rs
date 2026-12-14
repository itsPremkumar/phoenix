pub mod util;

pub mod agent_rearrange;
pub mod batched_grid;
pub mod concurrent;
pub mod round_robin;
pub mod sequential;

pub mod groupchat;
pub mod hierarchical;
pub mod majority_voting;
pub mod mixture_of_agents;
pub mod spreadsheet;

pub mod agent_loader;
pub mod agent_registry;
pub mod agent_router;
pub mod model_router;
pub mod multi_agent_router;

pub mod graph_workflow;
pub mod heavy_swarm;
pub mod phased_fan_out;
pub mod planner_generator_evaluator;
pub mod planner_worker;

pub mod auto_swarm_builder;
pub mod council;
pub mod cron_job;
pub mod misc_structures;
pub mod reasoning;
pub mod swarm_router;

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::SwarmLlm;
use crate::swarms::store::{now_string, RunEventRecord, RunState, SwarmsStore};
use crate::swarms::types::{generate_id, OutputType, SwarmType};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub struct SwarmContext {
    pub llm: Arc<dyn SwarmLlm>,
    pub store: Option<Arc<dyn SwarmsStore>>,
    /// The model agents run on when a spec names none. Empty defers to the
    /// model router's configured default model.
    pub default_model: String,
    pub max_workers: usize,
    pub verbose: bool,
    pub default_output_type: OutputType,
}

impl SwarmContext {
    pub fn new(llm: Arc<dyn SwarmLlm>) -> Self {
        Self {
            llm,
            store: None,
            default_model: String::new(),
            max_workers: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4),
            verbose: false,
            default_output_type: OutputType::Dict,
        }
    }

    pub fn with_store(mut self, store: Arc<dyn SwarmsStore>) -> Self {
        self.store = Some(store);
        self
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.default_model = model.into();
        self
    }

    pub fn with_max_workers(mut self, workers: usize) -> Self {
        self.max_workers = workers;
        self
    }

    pub async fn begin_run(
        &self,
        swarm_type: SwarmType,
        swarm_name: &str,
        task: &str,
    ) -> Option<String> {
        let store = self.store.as_ref()?;
        let run_id = generate_id("run");
        let record = crate::swarms::store::SwarmRunRecord {
            run_id: run_id.clone(),
            swarm_type: swarm_type.as_str().to_owned(),
            swarm_name: swarm_name.to_owned(),
            task: task.to_owned(),
            state: RunState::Running,
            output: None,
            error: None,
            usage: Value::Null,
            created_at: now_string(),
            updated_at: now_string(),
            finished_at: None,
        };
        if let Err(e) = store.put_run(&record).await {
            tracing::debug!(error = %e, "failed to persist run start");
            return None;
        }
        self.record_event(
            &run_id,
            "run_started",
            swarm_type.as_str(),
            json!({"task": task, "swarm_name": swarm_name}),
        )
        .await;
        Some(run_id)
    }

    pub async fn finish_run(
        &self,
        run_id: &Option<String>,
        result: std::result::Result<&Value, &SwarmsError>,
    ) {
        let Some(run_id) = run_id else { return };
        let Some(store) = self.store.as_ref() else {
            return;
        };
        match result {
            Ok(output) => {
                let _ = store
                    .update_run(
                        run_id,
                        RunState::Completed,
                        Some(&output.to_string()),
                        None,
                        None,
                    )
                    .await;
                self.record_event(run_id, "run_completed", "system", json!({}))
                    .await;
            }
            Err(e) => {
                let _ = store
                    .update_run(run_id, RunState::Failed, None, Some(&e.to_string()), None)
                    .await;
                self.record_event(
                    run_id,
                    "run_failed",
                    "system",
                    json!({"error": e.to_string()}),
                )
                .await;
            }
        }
    }

    pub async fn record_event(&self, run_id: &str, kind: &str, actor: &str, payload: Value) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let event = RunEventRecord {
            event_id: generate_id("event"),
            run_id: run_id.to_owned(),
            seq: 0,
            kind: kind.to_owned(),
            actor: actor.to_owned(),
            payload,
            created_at: now_string(),
        };
        if let Err(e) = store.append_run_event(&event).await {
            tracing::debug!(error = %e, "failed to persist run event");
        }
    }
}

#[async_trait]
pub trait SwarmStructure: Send + Sync {
    fn swarm_type(&self) -> SwarmType;
    fn name(&self) -> &str;
    fn conversation(&self) -> Arc<Conversation>;
    async fn run(&self, task: &str) -> Result<Value>;
}

macro_rules! impl_structure {
    ($t:ty, $kind:expr) => {
        #[::async_trait::async_trait]
        impl $crate::swarms::structures::SwarmStructure for $t {
            fn swarm_type(&self) -> $crate::swarms::types::SwarmType {
                $kind
            }

            fn name(&self) -> &str {
                &self.name
            }

            fn conversation(&self) -> std::sync::Arc<$crate::swarms::conversation::Conversation> {
                self.conversation.read().clone()
            }

            async fn run(&self, task: &str) -> $crate::swarms::error::Result<serde_json::Value> {
                self.run_impl(task).await
            }
        }
    };
}

pub(crate) use impl_structure;

/// Shared body for the per-structure `run_impl` methods: record the run,
/// execute the structure, then record the outcome. `self` and `task` are passed
/// in explicitly because macro_rules! identifiers are hygienic — a bare `self`
/// or `task` written here would not bind to the caller's method parameters.
macro_rules! run_impl_body {
    ($s:expr, $task:expr, $kind:expr) => {{
        let run_id = $s.ctx.begin_run($kind, &$s.name, $task).await;
        let result = $s.execute($task).await;
        $s.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }};
}
pub(crate) use run_impl_body;

/// Variant for structures whose `execute` also needs the run id.
macro_rules! run_impl_body_with_id {
    ($s:expr, $task:expr, $kind:expr) => {{
        let run_id = $s.ctx.begin_run($kind, &$s.name, $task).await;
        let result = $s.execute($task, run_id.as_ref()).await;
        $s.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }};
}
pub(crate) use run_impl_body_with_id;

pub fn agent_from_spec(
    spec: &crate::swarms::types::AgentSpec,
    ctx: &SwarmContext,
) -> Arc<SwarmAgent> {
    let mut builder = SwarmAgent::builder(&spec.agent_name, ctx.llm.clone())
        .description(spec.description.clone())
        .role(spec.role.clone())
        .system_prompt(spec.system_prompt.clone())
        .max_loops(spec.max_loops)
        .model_name(spec.resolved_model(&ctx.default_model));
    if let Some(max_tokens) = spec.max_tokens {
        builder = builder.max_tokens(max_tokens);
    }
    builder = builder.temperature(spec.temperature);
    Arc::new(builder.build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;

    fn spec(value: serde_json::Value) -> crate::swarms::types::AgentSpec {
        serde_json::from_value(value).expect("a valid agent spec")
    }

    #[test]
    fn a_new_context_leaves_the_model_choice_to_the_router() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        assert_eq!(ctx.default_model, "");
    }

    #[test]
    fn agent_from_spec_defers_an_unset_model_to_the_context() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])))
            .with_model("context-default");
        let agent = agent_from_spec(&spec(json!({"agent_name": "worker"})), &ctx);
        assert_eq!(agent.model_name, "context-default");
    }

    #[test]
    fn agent_from_spec_keeps_an_explicit_model() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])))
            .with_model("context-default");
        let agent = agent_from_spec(
            &spec(json!({"agent_name": "worker", "model_name": "gpt-5.4"})),
            &ctx,
        );
        assert_eq!(agent.model_name, "gpt-5.4");
    }

    #[test]
    fn agent_from_spec_only_pins_an_explicit_token_budget() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let unbounded = agent_from_spec(&spec(json!({"agent_name": "worker"})), &ctx);
        assert_eq!(unbounded.max_tokens, None);
        let bounded = agent_from_spec(
            &spec(json!({"agent_name": "worker", "max_tokens": 8192})),
            &ctx,
        );
        assert_eq!(bounded.max_tokens, Some(8192));
    }

    #[tokio::test]
    async fn run_tracking_persists() {
        let store = Arc::new(crate::swarms::store::MemorySwarmsStore::new());
        store.migrate().await.unwrap();
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec!["ok"])))
            .with_store(store.clone());
        let run_id = ctx
            .begin_run(SwarmType::SequentialWorkflow, "test-swarm", "task")
            .await;
        assert!(run_id.is_some());
        ctx.finish_run(&run_id, Ok(&json!({"out": "done"}))).await;
        let runs = store.list_runs(None, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].state, RunState::Completed);
        let events = store.list_run_events(&runs[0].run_id, 10).await.unwrap();
        assert!(events.iter().any(|e| e.kind == "run_completed"));
    }
}
