//! Storage-neutral parent/child topology for thread-spawned agents.
//!
//! This is a port of `codex-rs/agent-graph-store`. The trait, error type and
//! status enum are unchanged; the SQLite facade (`LocalAgentGraphStore` over
//! `codex_state`) is replaced by [`SurrealAgentGraphStore`], which persists the
//! same edges in Phoenix's SurrealDB datastore through the shared
//! [`phoenix_storage_surrealdb::engine::SurrealEngine`]. An
//! [`InMemoryAgentGraphStore`] is provided for tests and ephemeral sessions so
//! the trait keeps more than one backend, as its contract requires.
//!
//! # Thread identifiers
//!
//! The original trait took `codex_protocol::ThreadId`. That crate is not being
//! ported, so this crate defines a minimal, UUID-backed [`ThreadId`] newtype
//! with the surface the trait actually needs: cheap to copy, hashable,
//! orderable, serde-transparent, and formatted as the canonical hyphenated
//! UUID string. No heavier protocol dependency is pulled in.

mod error;
mod in_memory;
mod store;
mod surreal_store;
mod types;

pub use error::AgentGraphStoreError;
pub use error::AgentGraphStoreResult;
pub use in_memory::InMemoryAgentGraphStore;
pub use store::AgentGraphStore;
pub use store::AgentGraphStoreFuture;
pub use surreal_store::SurrealAgentGraphStore;
pub use types::ThreadId;
pub use types::ThreadSpawnEdgeStatus;
