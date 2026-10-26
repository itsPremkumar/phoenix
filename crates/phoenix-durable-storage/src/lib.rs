//! The SurrealDB backend for Phoenix Durable — the only persistent storage
//! implementation (ADR-012), plus the conformance suite every backend must pass.

pub mod backend;
pub mod conformance;

pub use backend::{SurrealEndpoint, SurrealStorage};
