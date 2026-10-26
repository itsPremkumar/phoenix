//! Engine-agnostic core for the Phoenix memory framework.
//!
//! `core` defines the vocabulary every other module builds on: identifiers,
//! the cognitive tiers, the memory-kind catalog, provenance, temporal fields,
//! the universal `MemoryRecord`, and the trait contracts (`PluginBackend`,
//! `Store`, `Retriever`, `Embedder`, `Lifecycle`, `MemoryPlugin`).
//!
//! Nothing in `core` depends on SurrealDB or any concrete backend, so the
//! contracts can be implemented by any storage engine (only SurrealDB is
//! shipped in this project).

mod context;
mod errors;
mod kind;
mod provenance;
mod record;
mod state;
mod temporal;
mod tier;
mod traits;
mod types;

pub use context::*;
pub use errors::*;
pub use kind::*;
pub use provenance::*;
pub use record::*;
pub use state::*;
pub use temporal::*;
pub use tier::*;
pub use traits::*;
pub use types::*;
