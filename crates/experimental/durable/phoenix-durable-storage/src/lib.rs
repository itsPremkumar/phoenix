//! The SurrealDB backend for Phoenix Durable — the only persistent storage
//! implementation (ADR-012), plus the conformance suite every backend must pass.
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub mod backend;
pub mod conformance;

pub use backend::{SurrealEndpoint, SurrealStorage};
