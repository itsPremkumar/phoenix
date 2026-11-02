//! The cognition superstructure for Phoenix memory.
#![allow(unused_imports, unused_variables, unused_assignments, dead_code)]
//!
//! Phoenix's durable memory store (`phoenix-memory`, on SurrealDB) keeps records,
//! hybrid retrieval and consolidation. This crate adds the systems research calls
//! for but a record store cannot compute: the bi-temporal entity knowledge graph,
//! hippocampal (personalized-PageRank) retrieval, agentic (A-MEM style) memory
//! evolution, the reflection tree, Generative-Agents memory-stream scoring, the
//! forgetting schedulers (Ebbinghaus decay, SM-2 spaced repetition, capacity
//! eviction), the adaptive retrieval bandit, affect, metamemory, prospective cues,
//! the swarm blackboard, distilled profiles, memory handoffs, and the in-process
//! sensory and working buffers.
//!
//! # The storage rule
//!
//! SurrealDB is the authoritative store for all of this state; the tables live in
//! `phoenix-storage-surrealdb::schema::COGNITION_SCHEMA` and the typed access layer
//! is [`repo::CognitionRepo`]. The algorithms here (PageRank, label propagation,
//! the bandit, the decay math) are Rust because SurrealQL cannot express them — the
//! *results* are always written back into the tables.
//!
//! # The layout
//!
//! | Module | Memory system |
//! |---|---|
//! | [`graph`] | bi-temporal entity KG: extraction, fuzzy matching, invalidation |
//! | [`hippo`] | HippoRAG-style personalized PageRank multi-hop retrieval |
//! | [`communities`] | label-propagation communities over the fact graph |
//! | [`zettel`] | A-MEM Zettelkasten linking + memory evolution |
//! | [`stream`] | memory-stream scoring (recency × importance × relevance) |
//! | [`reflection`] | the reflection tree |
//! | [`forgetting`] | Ebbinghaus decay, SM-2 scheduling, eviction sweeps |
//! | [`bandit`] | UCB1 strategy selection over retrieval arms |
//! | [`affect`] | mood state + mood-congruent recall biasing |
//! | [`metamemory`] | calibration, known-unknowns, the health report |
//! | [`prospective`] | cue engine for intentions |
//! | [`blackboard`] | swarm shared memory with write policies |
//! | [`profiles`] | distilled entity/user/bot/project profiles |
//! | [`sensory`] | the in-process sensory (echoic) ring buffer |
//! | [`working`] | the paged working set with pinning and spilling |
//! | [`handoff`] | memory snapshots handed between agents |
//! | [`dream`] | the sleep-time orchestrator |
//! | [`os`] | the agent-local memory OS coordinator |
//! | [`portable`] | versioned import/export bundles |
//! | [`tools`] | model-callable memory operations |
//! | [`service`] | the [`service::CognitionService`] facade the runtime wires in |
//!
//! Source files are grouped physically under `core/`, `context/`, `graph/`,
//! `retrieval/`, `agent_state/`, `coordination/`, `maintenance/`, `operations/`,
//! `plugins/`, `storage/`, and `interfaces/`. The declarations below preserve the
//! public one-module-per-system paths while the implementation is organized by
//! responsibility.

#[path = "agent_state/affect.rs"]
pub mod affect;
#[path = "retrieval/bandit.rs"]
pub mod bandit;
#[path = "coordination/blackboard.rs"]
pub mod blackboard;
#[path = "graph/causality.rs"]
pub mod causality;
#[path = "graph/communities.rs"]
pub mod communities;
#[path = "context/compress.rs"]
pub mod compress;
#[path = "maintenance/dream.rs"]
pub mod dream;
#[path = "maintenance/forgetting.rs"]
pub mod forgetting;
#[path = "graph/graph.rs"]
pub mod graph;
#[path = "coordination/handoff.rs"]
pub mod handoff;
#[path = "graph/hierarchy.rs"]
pub mod hierarchy;
#[path = "retrieval/hippo.rs"]
pub mod hippo;
#[path = "agent_state/metamemory.rs"]
pub mod metamemory;
#[path = "coordination/memory_os.rs"]
pub mod os;
#[path = "plugins/plugin.rs"]
pub mod plugin;
#[path = "maintenance/profiles.rs"]
pub mod profiles;
#[path = "operations/portable.rs"]
pub mod portable;
#[path = "maintenance/prospective.rs"]
pub mod prospective;
#[path = "maintenance/reflection.rs"]
pub mod reflection;
#[path = "storage/repo.rs"]
pub mod repo;
#[path = "maintenance/skills.rs"]
pub mod skills;
#[path = "agent_state/sensory.rs"]
pub mod sensory;
#[path = "core/service.rs"]
pub mod service;
#[path = "retrieval/stream.rs"]
pub mod stream;
#[path = "coordination/tomind.rs"]
pub mod tomind;
#[path = "interfaces/tools.rs"]
pub mod tools;
#[path = "core/types.rs"]
pub mod types;
#[path = "agent_state/working.rs"]
pub mod working;
#[path = "retrieval/zettel.rs"]
pub mod zettel;
pub mod router;

pub use router::create_router;
pub use repo::CognitionRepo;
pub use phoenix_memory::MemoryType;
pub use plugin::{
    CognitionAffectCapability, CognitionBanditCapability, CognitionBlackboardCapability,
    CognitionCaptureCapability, CognitionCausalityCapability, CognitionCommunitiesCapability,
    CognitionCompressionCapability, CognitionContextCapability, CognitionDreamCapability,
    CognitionForgettingCapability, CognitionGraphCapability, CognitionHandoffCapability,
    CognitionHierarchyCapability, CognitionHippoCapability, CognitionMemoryOsCapability,
    CognitionMetamemoryCapability, CognitionPlugin, CognitionPortableCapability,
    CognitionProfileCapability, CognitionProspectiveCapability, CognitionReflectionCapability,
    CognitionSearchCapability, CognitionSkillsCapability, CognitionToMindCapability,
    CognitionToolsCapability, CognitionWorkingCapability, CognitionZettelCapability,
};
pub use service::{service_from_config, CognitionService};
pub use types::*;
