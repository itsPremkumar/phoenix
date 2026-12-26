use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::structures::agent_rearrange::AgentRearrange;
use crate::swarms::structures::agent_router::AgentRouter;
use crate::swarms::structures::batched_grid::BatchedGridWorkflow;
use crate::swarms::structures::concurrent::ConcurrentWorkflow;
use crate::swarms::structures::council::{
    CouncilAsAJudge, CouncilMember, DebateWithJudge, LlmCouncil,
};
use crate::swarms::structures::graph_workflow::GraphWorkflow;
use crate::swarms::structures::heavy_swarm::{HeavySwarm, SwarmVariant};
use crate::swarms::structures::hierarchical::{HierarchicalSwarm, HierarchicalSwarmOptions};
use crate::swarms::structures::misc_structures::{
    AdvisorSwarm, AuctionSwarm, Broadcast, ForestSwarm, OneToOne, SelfMoaSeq, SelfMoaSeqOptions,
    Tree,
};
use crate::swarms::structures::mixture_of_agents::MixtureOfAgents;
use crate::swarms::structures::model_router::ModelRouter;
use crate::swarms::structures::multi_agent_router::MultiAgentRouter;
use crate::swarms::structures::phased_fan_out::{
    PhasedFanOutWorkflow, PhasedFanOutWorkflowOptions,
};
use crate::swarms::structures::planner_generator_evaluator::PlannerGeneratorEvaluator;
use crate::swarms::structures::planner_worker::PlannerWorkerSwarm;
use crate::swarms::structures::reasoning::{
    GkpAgent, ReasoningDuo, ReflexionAgent, SelfConsistencyAgent, TreeOfThoughts,
    TreeSearchAlgorithm,
};
use crate::swarms::structures::round_robin::RoundRobinSwarm;
use crate::swarms::structures::sequential::{SequentialWorkflow, SequentialWorkflowOptions};
use crate::swarms::structures::spreadsheet::SpreadSheetSwarm;
use crate::swarms::structures::SwarmContext;
use crate::swarms::structures::SwarmStructure;
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::Value;
use std::sync::Arc;

pub const ROUTER_SUPPORTED: &[SwarmType] = &[
    SwarmType::AgentRearrange,
    SwarmType::MixtureOfAgents,
    SwarmType::SequentialWorkflow,
    SwarmType::ConcurrentWorkflow,
    SwarmType::GroupChat,
    SwarmType::MultiAgentRouter,
    SwarmType::HierarchicalSwarm,
    SwarmType::MajorityVoting,
    SwarmType::CouncilAsAJudge,
    SwarmType::HeavySwarm,
    SwarmType::LlmCouncil,
    SwarmType::DebateWithJudge,
    SwarmType::RoundRobin,
    SwarmType::PlannerWorkerSwarm,
];

#[derive(Debug, Clone, Default)]
pub struct SwarmRouterSettings {
    pub max_loops: usize,
    pub rearrange_flow: Option<String>,
    pub output_type: Option<OutputType>,
    pub heavy_swarm_variant: Option<String>,
    pub heavy_swarm_timeout_secs: Option<u64>,
    pub council_judge_model_name: Option<String>,
}

impl SwarmRouterSettings {
    pub fn new() -> Self {
        Self {
            max_loops: 1,
            ..Default::default()
        }
    }

    pub fn max_loops(mut self, max_loops: usize) -> Self {
        self.max_loops = max_loops;
        self
    }

    pub fn flow(mut self, flow: impl Into<String>) -> Self {
        self.rearrange_flow = Some(flow.into());
        self
    }

    pub fn output_type(mut self, output_type: OutputType) -> Self {
        self.output_type = Some(output_type);
        self
    }
}

pub fn build_structure(
    ctx: &SwarmContext,
    name: &str,
    swarm_type: SwarmType,
    agents: Vec<Arc<SwarmAgent>>,
    settings: &SwarmRouterSettings,
) -> Result<Box<dyn SwarmStructure>> {
    if agents.is_empty() {
        return Err(SwarmsError::invalid(
            "SwarmRouter requires at least one agent",
        ));
    }
    let output_type = settings.output_type.unwrap_or(OutputType::Dict);
    let max_loops = settings.max_loops.max(1);
    Ok(match swarm_type {
        SwarmType::AgentRearrange => {
            let Some(flow) = &settings.rearrange_flow else {
                return Err(SwarmsError::invalid(
                    "rearrange_flow is required for swarm_type='AgentRearrange'",
                ));
            };
            Box::new(AgentRearrange::new(
                ctx.clone(),
                name,
                agents,
                flow,
                max_loops,
                output_type,
                false,
                None,
            )?)
        }
        SwarmType::MixtureOfAgents => {
            if agents.len() < 4 {
                return Err(SwarmsError::invalid(
                    "MixtureOfAgents needs >=3 workers plus an aggregator (last agent)",
                ));
            }
            let (workers, aggregator) = agents.split_at(agents.len() - 1);
            Box::new(MixtureOfAgents::new(
                ctx.clone(),
                name,
                workers.to_vec(),
                Some(aggregator[0].clone()),
                max_loops,
                1,
            )?)
        }
        SwarmType::SequentialWorkflow => Box::new(SequentialWorkflow::new(
            ctx.clone(),
            SequentialWorkflowOptions {
                name: name.to_string(),
                agents,
                max_loops,
                output_type,
                team_awareness: false,
                drift_detection: false,
                drift_threshold: 0.75,
                drift_max_retries: 3,
            },
        )),
        SwarmType::ConcurrentWorkflow => Box::new(ConcurrentWorkflow::new(
            ctx.clone(),
            name,
            agents,
            max_loops,
            output_type,
            crate::swarms::structures::concurrent::OnError::Store,
        )),
        SwarmType::GroupChat => Box::new(GroupChat::new(
            ctx.clone(),
            name,
            agents,
            max_loops + 1,
            0.5,
            0.3,
            1,
            output_type,
        )?),
        SwarmType::MultiAgentRouter => Box::new(MultiAgentRouter::new(
            ctx.clone(),
            name,
            agents,
            output_type,
            true,
        )?),
        SwarmType::HierarchicalSwarm => Box::new(HierarchicalSwarm::new(
            ctx.clone(),
            HierarchicalSwarmOptions {
                name: name.to_string(),
                director: None,
                agents,
                max_loops,
                output_type,
                director_feedback_on: false,
                agent_as_judge: false,
                parallel_execution: true,
                max_agent_retries: 1,
                max_reassignment_attempts: 1,
            },
        )?),
        SwarmType::MajorityVoting => Box::new(MajorityVoting::new(
            ctx.clone(),
            name,
            agents,
            None,
            max_loops,
            output_type,
        )?),
        SwarmType::CouncilAsAJudge => {
            let model = settings
                .council_judge_model_name
                .clone()
                .unwrap_or_else(|| ctx.default_model.clone());
            Box::new(CouncilAsAJudge::new(
                ctx.clone(),
                name,
                model,
                Vec::new(),
                max_loops,
                output_type,
            ))
        }
        SwarmType::HeavySwarm => {
            let variant = match settings.heavy_swarm_variant.as_deref() {
                Some(value) => SwarmVariant::parse(value)?,
                None => SwarmVariant::Default,
            };
            Box::new(HeavySwarm::new(
                ctx.clone(),
                name,
                variant,
                settings.heavy_swarm_timeout_secs.unwrap_or(900),
                max_loops,
                output_type,
            ))
        }
        SwarmType::LlmCouncil => {
            let members: Vec<CouncilMember> = agents
                .iter()
                .map(|agent| CouncilMember::new(agent.name.clone(), agent.model_name.clone(), 0.7))
                .collect();
            Box::new(LlmCouncil::new(
                ctx.clone(),
                name,
                members,
                settings
                    .council_judge_model_name
                    .clone()
                    .unwrap_or_else(|| ctx.default_model.clone()),
                output_type,
            )?)
        }
        SwarmType::DebateWithJudge => Box::new(DebateWithJudge::new(
            ctx.clone(),
            name,
            agents,
            max_loops,
            output_type,
        )?),
        SwarmType::RoundRobin => Box::new(RoundRobinSwarm::new(
            ctx.clone(),
            name,
            agents,
            max_loops,
            output_type,
        )?),
        SwarmType::PlannerWorkerSwarm => Box::new(PlannerWorkerSwarm::new(
            ctx.clone(),
            name,
            agents,
            max_loops,
            ctx.max_workers,
            output_type,
        )?),
        SwarmType::BatchedGridWorkflow => Box::new(BatchedGridWorkflow::new(
            ctx.clone(),
            name,
            agents,
            max_loops,
        )?),
        SwarmType::GraphWorkflow => {
            let mut workflow = GraphWorkflow::new(ctx.clone(), name, max_loops, None);
            for agent in &agents {
                workflow.add_node(agent.clone());
            }
            Box::new(workflow)
        }
        SwarmType::PhasedFanOutWorkflow => Box::new(PhasedFanOutWorkflow::new(
            ctx.clone(),
            PhasedFanOutWorkflowOptions {
                name: name.to_string(),
                lead: None,
                agents,
                allow_inline_agents: true,
                max_agents: 1000,
                max_concurrent_agents: 16,
                max_retries: 2,
                max_plan_attempts: 3,
                output_type,
            },
        )),
        SwarmType::PlannerGeneratorEvaluator => Box::new(PlannerGeneratorEvaluator::new(
            ctx.clone(),
            name,
            10,
            3,
            Default::default(),
            output_type,
        )),
        SwarmType::SelfMoaSeq => {
            let model = agents[0].model_name.clone();
            Box::new(SelfMoaSeq::new(
                ctx.clone(),
                SelfMoaSeqOptions {
                    name: name.to_string(),
                    model_name: model,
                    temperature: 0.7,
                    num_samples: 30,
                    window_size: 6,
                    reserved_slots: 3,
                    max_loops: 10,
                    output_type,
                },
            ))
        }
        SwarmType::AdvisorSwarm => {
            let (executor, advisor) = agents.split_at(agents.len() - 1);
            Box::new(AdvisorSwarm::new(
                ctx.clone(),
                name,
                executor[0].clone(),
                advisor[0].clone(),
                3,
                max_loops,
                output_type,
            ))
        }
        SwarmType::AuctionSwarm => Box::new(AuctionSwarm::new(
            ctx.clone(),
            name,
            agents,
            1,
            output_type,
        )?),
        SwarmType::TreeSwarm => {
            let tree = Tree::new(name, agents);
            Box::new(ForestSwarm::new(
                ctx.clone(),
                name,
                vec![tree],
                output_type,
            )?)
        }
        SwarmType::SpreadSheetSwarm => Box::new(SpreadSheetSwarm::new(
            ctx.clone(),
            name,
            agents,
            max_loops,
            None,
        )?),
        SwarmType::Broadcast => {
            let (sender, receivers) = agents.split_at(1);
            Box::new(Broadcast::new(
                ctx.clone(),
                name,
                sender[0].clone(),
                receivers.to_vec(),
                output_type,
            )?)
        }
        SwarmType::OneToOne => {
            let (pair, rest) = agents.split_at(2.min(agents.len()));
            if !rest.is_empty() {
                return Err(SwarmsError::invalid("OneToOne takes exactly two agents"));
            }
            Box::new(OneToOne::new(
                ctx.clone(),
                name,
                pair[0].clone(),
                pair[1].clone(),
                max_loops,
                output_type,
            ))
        }
        SwarmType::OneToThree => {
            let (sender, receivers) = agents.split_at(1);
            let cast: Vec<Arc<SwarmAgent>> = receivers.to_vec();
            Box::new(crate::swarms::structures::misc_structures::OneToThree::new(
                ctx.clone(),
                name,
                sender[0].clone(),
                cast,
                output_type,
            )?)
        }
        SwarmType::OneOnOneDebate | SwarmType::ExpertPanelDiscussion => Box::new(
            DebateWithJudge::new(ctx.clone(), name, agents, max_loops, output_type)?,
        ),
        SwarmType::ReasoningDuo => {
            let reasoning_model = agents[0].model_name.clone();
            let main_model = agents
                .last()
                .map(|a| a.model_name.clone())
                .unwrap_or(reasoning_model.clone());
            Box::new(ReasoningDuo::new(
                ctx.clone(),
                name,
                reasoning_model,
                main_model,
                max_loops,
                output_type,
            ))
        }
        SwarmType::SelfConsistency => Box::new(SelfConsistencyAgent::new(
            ctx.clone(),
            name,
            agents[0].model_name.clone(),
            5,
            0.7,
            output_type,
        )),
        SwarmType::TreeOfThoughts => Box::new(TreeOfThoughts::new(
            ctx.clone(),
            name,
            agents[0].model_name.clone(),
            TreeSearchAlgorithm::Bfs,
            3,
            3,
            0.5,
            output_type,
        )),
        SwarmType::Reflexion => Box::new(ReflexionAgent::new(
            ctx.clone(),
            name,
            agents[0].model_name.clone(),
            3,
            100,
            output_type,
        )),
        SwarmType::Gkp => Box::new(GkpAgent::new(
            ctx.clone(),
            name,
            agents[0].model_name.clone(),
            6,
            output_type,
        )),
        SwarmType::ModelRouter => Box::new(ModelRouter::new(
            ctx.clone(),
            name,
            Vec::new(),
            max_loops,
            output_type,
        )),
        SwarmType::AgentRouter => Box::new(AgentRouter::new(
            ctx.clone(),
            name,
            agents,
            1,
            // No embedding model is configured here; whoever wires an
            // embeddings function supplies the model it belongs to.
            String::new(),
            None,
            output_type,
        )?),
        SwarmType::AutoSwarmBuilder => {
            return Err(SwarmsError::invalid(
                "use AutoSwarmBuilder directly (it produces SwarmRouterConfigs, not runs)",
            ))
        }
    })
}

use crate::swarms::structures::groupchat::GroupChat;
use crate::swarms::structures::majority_voting::MajorityVoting;

pub struct SwarmRouter {
    ctx: SwarmContext,
    name: String,
    description: String,
    swarm_type: SwarmType,
    agents: Vec<Arc<SwarmAgent>>,
    settings: SwarmRouterSettings,
    fallback_types: Vec<SwarmType>,
    fallback_attempts: RwLock<Vec<Value>>,
    conversation: RwLock<Arc<Conversation>>,
}

impl SwarmRouter {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        description: impl Into<String>,
        swarm_type: SwarmType,
        agents: Vec<Arc<SwarmAgent>>,
        settings: SwarmRouterSettings,
        fallback_types: Vec<SwarmType>,
    ) -> Result<Self> {
        let routable = ROUTER_SUPPORTED.contains(&swarm_type)
            || matches!(
                swarm_type,
                SwarmType::BatchedGridWorkflow
                    | SwarmType::GraphWorkflow
                    | SwarmType::PhasedFanOutWorkflow
                    | SwarmType::PlannerGeneratorEvaluator
                    | SwarmType::SelfMoaSeq
                    | SwarmType::AdvisorSwarm
                    | SwarmType::AuctionSwarm
                    | SwarmType::TreeSwarm
                    | SwarmType::SpreadSheetSwarm
                    | SwarmType::Broadcast
                    | SwarmType::OneToOne
                    | SwarmType::OneToThree
                    | SwarmType::OneOnOneDebate
                    | SwarmType::ExpertPanelDiscussion
                    | SwarmType::ReasoningDuo
                    | SwarmType::SelfConsistency
                    | SwarmType::TreeOfThoughts
                    | SwarmType::Reflexion
                    | SwarmType::Gkp
                    | SwarmType::ModelRouter
                    | SwarmType::AgentRouter
            );
        if !routable {
            return Err(SwarmsError::invalid(format!(
                "swarm_type '{}' is not routable",
                swarm_type.as_str()
            )));
        }
        let name = name.into();
        build_structure(&ctx, &name, swarm_type, agents.clone(), &settings)?;
        Ok(Self {
            ctx,
            name,
            description: description.into(),
            swarm_type,
            agents,
            settings,
            fallback_types,
            fallback_attempts: RwLock::new(Vec::new()),
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    pub fn swarm_type(&self) -> SwarmType {
        self.swarm_type
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn fallback_attempts(&self) -> Vec<Value> {
        self.fallback_attempts.read().clone()
    }

    pub fn from_config(
        ctx: SwarmContext,
        config: &crate::swarms::types::SwarmRouterConfig,
    ) -> Result<Self> {
        let agents: Vec<Arc<SwarmAgent>> = config
            .agents
            .iter()
            .map(|spec| {
                let mut builder = SwarmAgent::builder(&spec.agent_name, ctx.llm.clone())
                    .description(spec.description.clone())
                    .role(spec.role.clone())
                    .system_prompt(spec.system_prompt.clone())
                    .max_loops(spec.max_loops)
                    .temperature(spec.temperature)
                    .model_name(spec.resolved_model(&ctx.default_model));
                if let Some(max_tokens) = spec.max_tokens {
                    builder = builder.max_tokens(max_tokens);
                }
                if let Some(rules) = &config.rules {
                    builder = builder.rules(rules.clone());
                }
                Arc::new(builder.build())
            })
            .collect();
        let settings = SwarmRouterSettings::new()
            .max_loops(1)
            .output_type(crate::swarms::types::OutputType::Dict);
        let settings = if let Some(flow) = &config.rearrange_flow {
            settings.flow(flow.clone())
        } else {
            settings
        };
        Self::new(
            ctx,
            config.name.clone(),
            config.description.clone(),
            config.swarm_type,
            agents,
            settings,
            Vec::new(),
        )
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self.ctx.begin_run(self.swarm_type, &self.name, task).await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        match build_structure(
            &self.ctx,
            &self.name,
            self.swarm_type,
            self.agents.clone(),
            &self.settings,
        ) {
            Ok(primary) => match primary.run(task).await {
                Ok(output) => {
                    *self.conversation.write() = primary.conversation();
                    return Ok(output);
                }
                Err(error) => self.record_attempt(self.swarm_type, &error),
            },
            Err(error) => self.record_attempt(self.swarm_type, &error),
        }
        for fallback_type in &self.fallback_types {
            match build_structure(
                &self.ctx,
                &self.name,
                *fallback_type,
                self.agents.clone(),
                &self.settings,
            ) {
                Ok(fallback) => match fallback.run(task).await {
                    Ok(output) => {
                        *self.conversation.write() = fallback.conversation();
                        return Ok(output);
                    }
                    Err(error) => self.record_attempt(*fallback_type, &error),
                },
                Err(error) => self.record_attempt(*fallback_type, &error),
            }
        }
        Err(SwarmsError::Run(format!(
            "all swarms failed for task '{task}' (primary: {}, fallbacks: {}); attempts: {}",
            self.swarm_type.as_str(),
            self.fallback_types
                .iter()
                .map(|t| t.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            self.fallback_attempts.read().len()
        )))
    }

    fn record_attempt(&self, swarm_type: SwarmType, error: &SwarmsError) {
        self.fallback_attempts.write().push(serde_json::json!({
            "swarm_type": swarm_type.as_str(),
            "error": error.to_string(),
        }));
    }
}

#[async_trait::async_trait]
impl SwarmStructure for SwarmRouter {
    fn swarm_type(&self) -> SwarmType {
        SwarmRouter::swarm_type(self)
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn conversation(&self) -> Arc<Conversation> {
        self.conversation.read().clone()
    }

    async fn run(&self, task: &str) -> Result<Value> {
        self.run_impl(task).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::llm::ScriptedLlm;
    use crate::swarms::types::OutputType;

    fn make(name: &str, text: &str) -> Arc<SwarmAgent> {
        Arc::new(SwarmAgent::new(
            name,
            Arc::new(ScriptedLlm::from_texts(vec![text])),
        ))
    }

    #[test]
    fn from_config_resolves_each_agents_model() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])))
            .with_model("context-default");
        let config: crate::swarms::types::SwarmRouterConfig =
            serde_json::from_value(serde_json::json!({
                "name": "cfg-router",
                "agents": [
                    {"agent_name": "pinned", "model_name": "gpt-5.4"},
                    {"agent_name": "unset"}
                ],
                "swarm_type": "sequential_workflow"
            }))
            .unwrap();
        let router = SwarmRouter::from_config(ctx, &config).unwrap();
        assert_eq!(router.agents[0].model_name, "gpt-5.4");
        assert_eq!(router.agents[1].model_name, "context-default");
    }

    #[tokio::test]
    async fn routes_to_sequential() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let agents = vec![make("a", "A!"), make("b", "B!")];
        let router = SwarmRouter::new(
            ctx,
            "router",
            "test router",
            SwarmType::SequentialWorkflow,
            agents,
            SwarmRouterSettings::new()
                .max_loops(1)
                .output_type(OutputType::Str),
            vec![],
        )
        .unwrap();
        let out = router.run("do the work").await.unwrap();
        assert!(out.as_str().unwrap().contains("B!"));
    }

    #[tokio::test]
    async fn primary_failure_falls_back() {
        use crate::swarms::error::SwarmsError;
        use crate::swarms::llm::{LlmRequest, LlmResponse, SwarmLlm};
        use async_trait::async_trait;

        #[derive(Debug)]
        struct FailingLlm;
        #[async_trait]
        impl SwarmLlm for FailingLlm {
            async fn complete(&self, _request: &LlmRequest) -> Result<LlmResponse> {
                Err(SwarmsError::llm("model", "simulated outage"))
            }
        }

        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let broken = Arc::new(SwarmAgent::new("a", Arc::new(FailingLlm)));
        let healthy = make("b", "B!");
        let router = SwarmRouter::new(
            ctx,
            "router",
            "fallback test",
            SwarmType::SequentialWorkflow,
            vec![broken, healthy],
            SwarmRouterSettings::new().output_type(OutputType::Str),
            vec![SwarmType::ConcurrentWorkflow],
        )
        .unwrap();
        let out = router.run("do it").await.unwrap();
        assert!(out.as_str().unwrap().contains("B!"));
        let attempts = router.fallback_attempts();
        assert!(attempts
            .iter()
            .any(|a| a["swarm_type"] == "sequential_workflow"));
    }

    #[tokio::test]
    async fn from_config_builds_and_runs() {
        let ctx = SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![])));
        let config: crate::swarms::types::SwarmRouterConfig =
            serde_json::from_value(serde_json::json!({
                "name": "cfg-router",
                "description": "generated",
                "agents": [
                    {"agent_name": "planner-bot", "system_prompt": "plan things"},
                    {"agent_name": "worker-bot", "system_prompt": "work things"}
                ],
                "swarm_type": "sequential_workflow",
                "rules": "be concise"
            }))
            .unwrap();
        let router = SwarmRouter::from_config(ctx, &config).unwrap();
        let out = router.run("task").await.unwrap();
        assert!(out.to_string().contains("worker-bot"));
    }
}
