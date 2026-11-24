use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryType {
    Working,
    Episodic,
    Semantic,
    Procedural,
    Prospective,

    ShortTerm,
    LongTerm,

    Conversational,
    Summary,
    Goal,
    Task,
    Preference,
    Project,
    Workspace,
    Agent,
    Shared,
    Knowledge,
    Temporal,

    Event,

    Sensory,
    Parametric,
    Reflective,

    Note,
    Declarative,
}

impl MemoryType {
    pub const ALL: &'static [MemoryType] = &[
        MemoryType::Working,
        MemoryType::Episodic,
        MemoryType::Semantic,
        MemoryType::Procedural,
        MemoryType::Prospective,
        MemoryType::ShortTerm,
        MemoryType::LongTerm,
        MemoryType::Conversational,
        MemoryType::Summary,
        MemoryType::Goal,
        MemoryType::Task,
        MemoryType::Preference,
        MemoryType::Project,
        MemoryType::Workspace,
        MemoryType::Agent,
        MemoryType::Shared,
        MemoryType::Knowledge,
        MemoryType::Temporal,
        MemoryType::Event,
        MemoryType::Sensory,
        MemoryType::Parametric,
        MemoryType::Reflective,
        MemoryType::Note,
        MemoryType::Declarative,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryType::Working => "working",
            MemoryType::Episodic => "episodic",
            MemoryType::Semantic => "semantic",
            MemoryType::Procedural => "procedural",
            MemoryType::Prospective => "prospective",
            MemoryType::ShortTerm => "short_term",
            MemoryType::LongTerm => "long_term",
            MemoryType::Conversational => "conversational",
            MemoryType::Summary => "summary",
            MemoryType::Goal => "goal",
            MemoryType::Task => "task",
            MemoryType::Preference => "preference",
            MemoryType::Project => "project",
            MemoryType::Workspace => "workspace",
            MemoryType::Agent => "agent",
            MemoryType::Shared => "shared",
            MemoryType::Knowledge => "knowledge",
            MemoryType::Temporal => "temporal",
            MemoryType::Event => "event",
            MemoryType::Sensory => "sensory",
            MemoryType::Parametric => "parametric",
            MemoryType::Reflective => "reflective",
            MemoryType::Note => "note",
            MemoryType::Declarative => "declarative",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        MemoryType::ALL
            .iter()
            .copied()
            .find(|memory_type| memory_type.as_str() == value)
    }

    pub fn cognitive_tier(&self) -> Option<phoenix_storage_surrealdb::Tier> {
        use phoenix_storage_surrealdb::Tier;
        match self {
            MemoryType::Working => Some(Tier::Working),
            MemoryType::Episodic => Some(Tier::Episodic),
            MemoryType::Semantic | MemoryType::Declarative => Some(Tier::Semantic),
            MemoryType::Procedural => Some(Tier::Procedural),
            MemoryType::Prospective => Some(Tier::Prospective),
            _ => None,
        }
    }

    pub fn default_retention_days(&self) -> u64 {
        match self {
            MemoryType::Sensory => 1,
            MemoryType::Working => 1,
            MemoryType::ShortTerm => 7,
            MemoryType::Prospective => 30,
            MemoryType::Conversational => 30,
            MemoryType::Event => 90,
            MemoryType::Episodic => 180,
            MemoryType::Reflective => 180,
            MemoryType::Summary => 365,
            MemoryType::Goal | MemoryType::Task => 365,
            MemoryType::Knowledge => 180,
            MemoryType::Semantic
            | MemoryType::Procedural
            | MemoryType::LongTerm
            | MemoryType::Temporal
            | MemoryType::Parametric
            | MemoryType::Project
            | MemoryType::Workspace
            | MemoryType::Agent
            | MemoryType::Shared
            | MemoryType::Preference => 3_650,
            MemoryType::Note | MemoryType::Declarative => 90,
        }
    }

    pub fn default_confidence(&self) -> f64 {
        match self {
            MemoryType::Preference => 0.8,
            MemoryType::Episodic => 0.7,
            MemoryType::Event | MemoryType::Conversational | MemoryType::Sensory => 0.9,
            MemoryType::Summary => 0.6,
            MemoryType::Parametric => 0.7,
            _ => 0.5,
        }
    }

    pub fn default_salience(&self) -> f64 {
        match self {
            MemoryType::Working | MemoryType::Sensory => 0.8,
            MemoryType::Goal | MemoryType::Task | MemoryType::Prospective => 0.7,
            MemoryType::Preference | MemoryType::Procedural | MemoryType::Parametric => 0.6,
            _ => 0.5,
        }
    }

    pub fn default_importance(&self) -> f64 {
        match self {
            MemoryType::Goal | MemoryType::Task | MemoryType::Preference => 0.8,
            MemoryType::Procedural | MemoryType::Parametric => 0.7,
            MemoryType::Semantic | MemoryType::LongTerm => 0.6,
            MemoryType::Sensory | MemoryType::Working => 0.3,
            _ => 0.5,
        }
    }

    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            MemoryType::Working
                | MemoryType::Sensory
                | MemoryType::ShortTerm
                | MemoryType::Conversational
        )
    }

    pub fn is_durable(&self) -> bool {
        !self.is_transient()
    }

    pub fn is_private(&self) -> bool {
        matches!(
            self,
            MemoryType::Preference | MemoryType::Agent | MemoryType::Sensory
        )
    }

    pub fn is_keyed_slot(&self) -> bool {
        matches!(
            self,
            MemoryType::Working | MemoryType::ShortTerm | MemoryType::Sensory
        )
    }

    pub fn requires_provenance(&self) -> bool {
        matches!(
            self,
            MemoryType::Semantic
                | MemoryType::Temporal
                | MemoryType::LongTerm
                | MemoryType::Knowledge
                | MemoryType::Procedural
        )
    }

    pub fn context_weight(&self) -> f64 {
        match self {
            MemoryType::Parametric => 1.0,
            MemoryType::Preference => 0.95,
            MemoryType::Goal | MemoryType::Task => 0.9,
            MemoryType::Procedural => 0.85,
            MemoryType::Working => 0.8,
            MemoryType::Semantic | MemoryType::LongTerm => 0.75,
            MemoryType::Prospective => 0.6,
            MemoryType::Summary => 0.55,
            MemoryType::Episodic => 0.5,
            MemoryType::Reflective => 0.45,
            MemoryType::Project
            | MemoryType::Workspace
            | MemoryType::Agent
            | MemoryType::Shared => 0.5,
            MemoryType::Knowledge | MemoryType::Temporal => 0.45,
            MemoryType::Event => 0.35,
            MemoryType::Conversational => 0.3,
            MemoryType::ShortTerm => 0.25,
            MemoryType::Sensory => 0.1,
            MemoryType::Note | MemoryType::Declarative => 0.4,
        }
    }
}
