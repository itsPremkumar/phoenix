//! `phoenix-memory-system` — an advanced, plugin-based, reusable agentic memory
//! framework backed by SurrealDB.
//!
//! Layout (every concern is its own folder, every memory type its own folder):
//! * `core`        — engine-agnostic types & trait contracts
//! * `plugin`      — manifest / registry / loader / macros
//! * `backends`    — storage engines (SurrealDB only in this project)
//! * `retrieval`   — recall strategies (exact / lexical / vector / hybrid / graph / temporal)
//! * `memory_types`— one folder per memory kind (working, episodic, semantic, …)
//! * `lifecycle`   — consolidation/dreaming, decay, reconciliation, reinforcement, forgetting
//! * `representations` — storage substrates (symbolic, vector, graph, memfs, …)
//! * `scope`       — owner/scope access control
//! * `observability` — traces, metrics, health
//! * `api`/`cli`/`sdk` — surfaces
//! * `bridges`     — non-destructive adapters to existing `crates/`

pub mod backends;
pub mod core;
pub mod lifecycle;
pub mod memory_types;
pub mod observations {
    pub use crate::observability::*;
}
pub mod observability;
pub mod plugin;
pub mod representations;
pub mod retrieval;
pub mod scope;

// Surface modules (compiled but optional in `default` to keep the lib lean).
pub mod api;
pub mod bridges;
pub mod sdk;

/// Convenience prelude: the most-used items.
pub mod prelude {
    pub use crate::core::*;
    pub use crate::plugin::{PluginManifest, PluginRegistry};
}
