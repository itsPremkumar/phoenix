use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::swarms::error::{Result, SwarmsError};

pub fn generate_id(prefix: &str) -> String {
    format!("{}-{}", prefix, uuid::Uuid::new_v4())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OutputType {
    List,
    Dict,
    #[default]
    Str,
    Final,
    Json,
    Yaml,
    DictAllExceptFirst,
    ListFinal,
    StrAllExceptFirst,
    DictFinal,
}

impl OutputType {
    pub fn parse(value: &str) -> Result<Self> {
        Ok(match value {
            "list" => Self::List,
            "dict" | "dictionary" => Self::Dict,
            "string" | "str" | "all" => Self::Str,
            "final" | "last" => Self::Final,
            "json" => Self::Json,
            "yaml" => Self::Yaml,
            "dict-all-except-first" => Self::DictAllExceptFirst,
            "list-final" => Self::ListFinal,
            "str-all-except-first" => Self::StrAllExceptFirst,
            "dict-final" => Self::DictFinal,
            other => {
                return Err(SwarmsError::invalid(format!(
                    "unknown output_type '{other}'"
                )))
            }
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Dict => "dict",
            Self::Str => "str",
            Self::Final => "final",
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::DictAllExceptFirst => "dict-all-except-first",
            Self::ListFinal => "list-final",
            Self::StrAllExceptFirst => "str-all-except-first",
            Self::DictFinal => "dict-final",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: TurnRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCallRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
}

impl ChatTurn {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: TurnRole::System,
            content: content.into(),
            name: None,
            tool_calls: None,
            tool_call_id: None,
            tool_name: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: TurnRole::User,
            content: content.into(),
            name: None,
            tool_calls: None,
            tool_call_id: None,
            tool_name: None,
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: TurnRole::Assistant,
            content: content.into(),
            name: None,
            tool_calls: None,
            tool_call_id: None,
            tool_name: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSnapshot {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cached_tokens: u64,
    pub reasoning_tokens: u64,
    /// False when the provider omitted usage; the numbers above are then
    /// placeholders, not a measured zero.
    pub usage_reported: bool,
}

impl UsageSnapshot {
    pub fn accumulate(&mut self, other: &UsageSnapshot) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.total_tokens += other.total_tokens;
        self.cached_tokens += other.cached_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
        self.usage_reported |= other.usage_reported;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSpec {
    pub agent_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default = "default_spec_temperature")]
    pub temperature: f32,
    #[serde(default = "default_spec_role")]
    pub role: String,
    #[serde(default = "default_spec_loops")]
    pub max_loops: usize,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub tools: Vec<Value>,
}

impl AgentSpec {
    /// The model this agent runs on: its own pin when it names one, otherwise
    /// the swarm context's configured default. An empty result defers to the
    /// model router's configured default model.
    pub fn resolved_model(&self, context_default: &str) -> String {
        self.model_name
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or(context_default)
            .to_owned()
    }
}

fn default_spec_temperature() -> f32 {
    0.5
}
fn default_spec_role() -> String {
    "worker".to_string()
}
fn default_spec_loops() -> usize {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmRouterConfig {
    #[serde(default = "generate_swarm_config_name")]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub agents: Vec<AgentSpec>,
    pub swarm_type: SwarmType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rearrange_flow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default)]
    pub multi_agent_collab_prompt: bool,
}

fn generate_swarm_config_name() -> String {
    generate_id("swarm")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmType {
    AgentRearrange,
    MixtureOfAgents,
    SequentialWorkflow,
    ConcurrentWorkflow,
    GroupChat,
    MultiAgentRouter,
    HierarchicalSwarm,
    MajorityVoting,
    CouncilAsAJudge,
    HeavySwarm,
    LlmCouncil,
    DebateWithJudge,
    RoundRobin,
    PlannerWorkerSwarm,
    AutoSwarmBuilder,
    GraphWorkflow,
    PhasedFanOutWorkflow,
    BatchedGridWorkflow,
    PlannerGeneratorEvaluator,
    SelfMoaSeq,
    AdvisorSwarm,
    AuctionSwarm,
    TreeSwarm,
    SpreadSheetSwarm,
    Broadcast,
    OneToOne,
    OneToThree,
    OneOnOneDebate,
    ExpertPanelDiscussion,
    ReasoningDuo,
    SelfConsistency,
    TreeOfThoughts,
    Reflexion,
    Gkp,
    ModelRouter,
    AgentRouter,
}

impl SwarmType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AgentRearrange => "agent_rearrange",
            Self::MixtureOfAgents => "mixture_of_agents",
            Self::SequentialWorkflow => "sequential_workflow",
            Self::ConcurrentWorkflow => "concurrent_workflow",
            Self::GroupChat => "group_chat",
            Self::MultiAgentRouter => "multi_agent_router",
            Self::HierarchicalSwarm => "hierarchical_swarm",
            Self::MajorityVoting => "majority_voting",
            Self::CouncilAsAJudge => "council_as_judge",
            Self::HeavySwarm => "heavy_swarm",
            Self::LlmCouncil => "llm_council",
            Self::DebateWithJudge => "debate_with_judge",
            Self::RoundRobin => "round_robin",
            Self::PlannerWorkerSwarm => "planner_worker_swarm",
            Self::AutoSwarmBuilder => "auto_swarm_builder",
            Self::GraphWorkflow => "graph_workflow",
            Self::PhasedFanOutWorkflow => "phased_fan_out_workflow",
            Self::BatchedGridWorkflow => "batched_grid_workflow",
            Self::PlannerGeneratorEvaluator => "planner_generator_evaluator",
            Self::SelfMoaSeq => "self_moa_seq",
            Self::AdvisorSwarm => "advisor_swarm",
            Self::AuctionSwarm => "auction_swarm",
            Self::TreeSwarm => "tree_swarm",
            Self::SpreadSheetSwarm => "spreadsheet_swarm",
            Self::Broadcast => "broadcast",
            Self::OneToOne => "one_to_one",
            Self::OneToThree => "one_to_three",
            Self::OneOnOneDebate => "one_on_one_debate",
            Self::ExpertPanelDiscussion => "expert_panel_discussion",
            Self::ReasoningDuo => "reasoning_duo",
            Self::SelfConsistency => "self_consistency",
            Self::TreeOfThoughts => "tree_of_thoughts",
            Self::Reflexion => "reflexion",
            Self::Gkp => "gkp",
            Self::ModelRouter => "model_router",
            Self::AgentRouter => "agent_router",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        let normalized = value.trim().to_lowercase().replace(['-', ' '], "_");
        Ok(match normalized.as_str() {
            "agentrearrange" | "agent_rearrange" => Self::AgentRearrange,
            "mixtureofagents" | "mixture_of_agents" => Self::MixtureOfAgents,
            "sequentialworkflow" | "sequential_workflow" => Self::SequentialWorkflow,
            "concurrentworkflow" | "concurrent_workflow" => Self::ConcurrentWorkflow,
            "groupchat" | "group_chat" => Self::GroupChat,
            "multiagentrouter" | "multi_agent_router" => Self::MultiAgentRouter,
            "hierarchicalswarm" | "hierarchical_swarm" => Self::HierarchicalSwarm,
            "majorityvoting" | "majority_voting" => Self::MajorityVoting,
            "councilasajudge" | "council_as_a_judge" | "council_as_judge" => Self::CouncilAsAJudge,
            "heavyswarm" | "heavy_swarm" => Self::HeavySwarm,
            "llmcouncil" | "llm_council" => Self::LlmCouncil,
            "debatewithjudge" | "debate_with_judge" => Self::DebateWithJudge,
            "roundrobin" | "round_robin" => Self::RoundRobin,
            "plannerworkerswarm" | "planner_worker_swarm" => Self::PlannerWorkerSwarm,
            "autoswarmbuilder" | "auto_swarm_builder" => Self::AutoSwarmBuilder,
            "graphworkflow" | "graph_workflow" => Self::GraphWorkflow,
            "phasedfanoutworkflow" | "phased_fan_out_workflow" => Self::PhasedFanOutWorkflow,
            "batchedgridworkflow" | "batched_grid_workflow" => Self::BatchedGridWorkflow,
            "plannergeneratorevaluator" | "planner_generator_evaluator" => {
                Self::PlannerGeneratorEvaluator
            }
            "selfmoaseq" | "self_moa_seq" => Self::SelfMoaSeq,
            "advisorswarm" | "advisor_swarm" => Self::AdvisorSwarm,
            "auctionswarm" | "auction_swarm" => Self::AuctionSwarm,
            "treeswarm" | "forest_swarm" | "tree_swarm" => Self::TreeSwarm,
            "spreadsheetswarm" | "spreadsheet_swarm" => Self::SpreadSheetSwarm,
            "broadcast" => Self::Broadcast,
            "onetoone" | "one_to_one" => Self::OneToOne,
            "onetothree" | "one_to_three" => Self::OneToThree,
            "oneononedebate" | "one_on_one_debate" => Self::OneOnOneDebate,
            "expertpaneldiscussion" | "expert_panel_discussion" => Self::ExpertPanelDiscussion,
            "reasoningduo" | "reasoning_duo" => Self::ReasoningDuo,
            "selfconsistency" | "self_consistency" => Self::SelfConsistency,
            "treeofthoughts" | "tree_of_thoughts" => Self::TreeOfThoughts,
            "reflexion" => Self::Reflexion,
            "gkp" => Self::Gkp,
            "modelrouter" | "model_router" => Self::ModelRouter,
            "agentrouter" | "agent_router" => Self::AgentRouter,
            other => {
                return Err(SwarmsError::invalid(format!(
                    "unknown swarm_type '{other}'"
                )))
            }
        })
    }
}

pub fn estimate_tokens(text: &str) -> u64 {
    phoenix_agent_types::usage::estimate_tokens_ceil(text)
}

#[cfg(test)]
mod tests {
    use super::AgentSpec;
    use serde_json::json;

    #[test]
    fn an_agent_spec_pins_no_model_or_token_budget_by_default() {
        let spec: AgentSpec = serde_json::from_value(json!({"agent_name": "worker"})).unwrap();
        assert_eq!(spec.model_name, None);
        assert_eq!(spec.max_tokens, None);
    }

    #[test]
    fn an_explicit_spec_model_is_kept_even_when_it_was_the_legacy_sentinel() {
        let spec: AgentSpec =
            serde_json::from_value(json!({"agent_name": "worker", "model_name": "gpt-5.4"}))
                .unwrap();
        assert_eq!(spec.model_name.as_deref(), Some("gpt-5.4"));
    }

    #[test]
    fn an_unset_spec_model_resolves_to_the_context_default() {
        let spec: AgentSpec = serde_json::from_value(json!({"agent_name": "worker"})).unwrap();
        assert_eq!(spec.resolved_model("context-default"), "context-default");
    }

    #[test]
    fn an_explicit_spec_model_ignores_the_context_default() {
        let spec: AgentSpec =
            serde_json::from_value(json!({"agent_name": "worker", "model_name": "explicit"}))
                .unwrap();
        assert_eq!(spec.resolved_model("context-default"), "explicit");
    }
}
