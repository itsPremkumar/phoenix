//! The cognition superstructure for Phoenix memory.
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
//! | [`service`] | the [`service::CognitionService`] facade the runtime wires in |

pub mod affect;
pub mod bandit;
pub mod blackboard;
pub mod causality;
pub mod communities;
pub mod compress;
pub mod dream;
pub mod forgetting;
pub mod graph;
pub mod handoff;
pub mod hierarchy;
pub mod hippo;
pub mod metamemory;
pub mod os;
pub mod plugin;
pub mod profiles;
pub mod prospective;
pub mod reflection;
pub mod repo;
pub mod skills;
pub mod sensory;
pub mod service;
pub mod stream;
pub mod tomind;
pub mod tools;
pub mod types;
pub mod working;
pub mod zettel;

pub use repo::CognitionRepo;
pub use plugin::CognitionPlugin;
pub use service::{service_from_config, CognitionService};
pub use types::*;
