//! Compatibility shim — the swarms orchestration surface now lives in
//! [`phoenix-swarm`](phoenix_swarm) as the module [`phoenix_swarm::swarms`].
//!
//! Every public item of the old `phoenix-swarms` crate is re-exported here
//! unchanged, so `use phoenix_swarms::...` paths keep compiling: the
//! autonomous [`agent`](phoenix_swarm::swarms::agent) module, the shared
//! [`conversation`](phoenix_swarm::swarms::conversation) transcript, tool
//! calling ([`tools`](phoenix_swarm::swarms::tools)), long-term memory
//! ([`memory`](phoenix_swarm::swarms::memory)), durable
//! [`store`](phoenix_swarm::swarms::store) persistence on SurrealDB, the
//! operator [`api`](phoenix_swarm::swarms::api), and the full catalogue of
//! multi-agent [`structures`](phoenix_swarm::swarms::structures). This crate
//! adds no code of its own; it will be retired only when no external caller
//! remains (see `docs/CRATE_CONSOLIDATION_PLAN.md`, Merge Group 1).

pub use phoenix_swarm::swarms::*;
