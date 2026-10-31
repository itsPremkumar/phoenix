//! The agent-memory taxonomy.
//!
//! Phoenix does not treat every memory category as a separate service or a separate
//! database. There is one record store, one id space and one lifecycle, and a record's
//! *type* says how it should be read, retained and budgeted.
//!
//! The taxonomy has four layers:
//!
//! * the **cognitive tiers** from the CoALA framework — working, episodic, semantic,
//!   procedural and prospective memory;
//! * the **time horizons** — short-term and long-term memory;
//! * the **content classes** Alpha's specification calls out — conversation, summary,
//!   goal, task, preference, project, workspace, agent, shared, knowledge, temporal and
//!   event memory;
//! * the **meta classes** — sensory (a raw, unprocessed buffer), parametric (an
//!   always-present compact profile) and reflective (a note about the agent's own
//!   reasoning).
//!
//! Scope and type are orthogonal. `scope` decides *who* may read a record (workspace,
//! project, agent, shared, user); `MemoryType` decides *what kind of thing* it is and
//! therefore how it decays, how much of the context budget it may take, and whether it
//! needs provenance before it may be treated as a fact.

use serde::{Deserialize, Serialize};

/// Every kind of memory a Phoenix agent can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryType {
    // ---- cognitive tiers ---------------------------------------------------
    /// In-context scratch state for the task currently being worked on.
    Working,
    /// A specific past event, kept together with the trace that produced it.
    Episodic,
    /// A fact distilled from one or more episodes.
    Semantic,
    /// A learned procedure: how to do a recurring thing.
    Procedural,
    /// An intention the system has not carried out yet.
    Prospective,

    // ---- time horizons -----------------------------------------------------
    /// Recent material that decays quickly unless it is reinforced.
    ShortTerm,
    /// Durable, consolidated knowledge that survives consolidation.
    LongTerm,

    // ---- content classes ----------------------------------------------------
    /// One turn of a conversation.
    Conversational,
    /// Compressed context that stands in for turns no longer kept verbatim.
    Summary,
    /// A goal the agent is pursuing.
    Goal,
    /// A task the agent is executing.
    Task,
    /// A stated or learned preference of a person, with privacy controls.
    Preference,
    /// Knowledge bound to one project.
    Project,
    /// Knowledge bound to one workspace.
    Workspace,
    /// Knowledge bound to one agent.
    Agent,
    /// Knowledge shared by several agents.
    Shared,
    /// Knowledge retrieved from outside the agent's own history.
    Knowledge,
    /// A fact that was only true during a bounded interval.
    Temporal,

    // ---- execution ---------------------------------------------------------
    /// A recorded execution or tool event.
    Event,

    // ---- meta --------------------------------------------------------------
    /// A raw, unprocessed input buffer.
    Sensory,
    /// A compact, always-present profile: the agent's standing knowledge of itself
    /// and its world. This is Phoenix's stand-in for knowledge that lives "in the
    /// weights" of a model.
    Parametric,
    /// A note the agent wrote about its own reasoning.
    Reflective,

    // ---- legacy ------------------------------------------------------------
    /// An unclassified note. The original flat store wrote these.
    Note,
    /// Explicitly declarative memory. The original flat store wrote these.
    Declarative,
}

impl MemoryType {
    /// Every type, in taxonomy order.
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

    /// The stable wire name.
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

    /// Parse a wire name. Unknown values are rejected rather than silently coerced:
    /// a memory whose type cannot be read has no defined lifecycle.
    pub fn parse(value: &str) -> Option<Self> {
        MemoryType::ALL
            .iter()
            .copied()
            .find(|memory_type| memory_type.as_str() == value)
    }

    /// The cognitive tier this type belongs to, when it belongs to one.
    ///
    /// The five cognitive tiers are the ones that have a structured projection in
    /// storage; everything else is a plain record with a type.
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

    /// How long a record of this type lives, in days. Zero means "until revoked".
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

    /// The default confidence for a record of this type.
    ///
    /// A fact the agent asserted about itself is not as trustworthy as a fact the user
    /// stated outright, and a raw sensory buffer is not a fact at all.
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

    /// The default salience for a record of this type.
    pub fn default_salience(&self) -> f64 {
        match self {
            MemoryType::Working | MemoryType::Sensory => 0.8,
            MemoryType::Goal | MemoryType::Task | MemoryType::Prospective => 0.7,
            MemoryType::Preference | MemoryType::Procedural | MemoryType::Parametric => 0.6,
            _ => 0.5,
        }
    }

    /// The default importance for a record of this type.
    pub fn default_importance(&self) -> f64 {
        match self {
            MemoryType::Goal | MemoryType::Task | MemoryType::Preference => 0.8,
            MemoryType::Procedural | MemoryType::Parametric => 0.7,
            MemoryType::Semantic | MemoryType::LongTerm => 0.6,
            MemoryType::Sensory | MemoryType::Working => 0.3,
            _ => 0.5,
        }
    }

    /// Whether the type is short-lived working state rather than durable knowledge.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            MemoryType::Working
                | MemoryType::Sensory
                | MemoryType::ShortTerm
                | MemoryType::Conversational
        )
    }

    /// Whether a record of this type is expected to survive a consolidation pass.
    pub fn is_durable(&self) -> bool {
        !self.is_transient()
    }

    /// Whether the type holds information that must not be shared by default.
    pub fn is_private(&self) -> bool {
        matches!(
            self,
            MemoryType::Preference | MemoryType::Agent | MemoryType::Sensory
        )
    }

    /// Whether the type's key names a *slot* that is overwritten in place.
    ///
    /// A working-memory slot holds "the current checkpoint", so writing to it again
    /// replaces what was there. A fact's key names its *subject* — "the database
    /// engine" — and two statements about the same subject are two records, because
    /// collapsing them would hide a contradiction instead of surfacing it.
    pub fn is_keyed_slot(&self) -> bool {
        matches!(
            self,
            MemoryType::Working | MemoryType::ShortTerm | MemoryType::Sensory
        )
    }

    /// Whether a record of this type needs provenance before it may be treated as fact.
    ///
    /// An inferred or learned record without a source is a guess. The specification is
    /// explicit that an uncertain inference must not become a permanent fact.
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

    /// How much of the context budget this type may claim, relative to the others.
    ///
    /// The numbers are weights, not shares: the budgeter divides the available bytes
    /// between the types that actually produced hits.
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
