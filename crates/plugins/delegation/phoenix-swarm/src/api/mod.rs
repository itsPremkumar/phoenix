//! Operator HTTP API for the swarm subsystem.
//!
//! This module is gated behind the `server` feature, which pulls in `axum` and
//! `tower-http`. It bundles the feature services into a single [`SwarmApiState`] and
//! exposes a router of audited operator controls plus worker-facing endpoints.
//!
//! All state-mutating operator endpoints require the explicitly configured
//! `X-Operator-Token` credential and emit a
//! [`RecoveryAction`](crate::types::SwarmEventKind::RecoveryAction) event so the
//! action is replayable and auditable. The router refuses operator actions when
//! no credential is configured.

#[cfg(feature = "server")]
pub mod routes;
#[cfg(feature = "server")]
pub mod server;

#[cfg(feature = "server")]
pub use routes::{plugin_router, router, SwarmApiState};

// Re-export the auth helpers so callers can build/inspect worker auth if needed.
#[cfg(feature = "server")]
pub use routes::{parse_bearer, AuthenticatedWorker};
