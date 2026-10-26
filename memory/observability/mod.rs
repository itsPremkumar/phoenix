//! Observability: recall/decision/response traces, metrics, and health probes.
//! All trace records are bounded and redacted (no secrets, no raw prompt dumps).

pub mod health;
pub mod metrics;
pub mod trace;
