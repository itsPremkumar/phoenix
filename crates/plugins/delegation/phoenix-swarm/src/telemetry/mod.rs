//! Operator telemetry for the swarm: point-in-time metrics, resumable event
//! streams with cursor-based duplicate tolerance, and dead-letter capture with
//! recovery.
//!
//! Every public type funnels through this module so the operator API can import
//! a single path (`crate::telemetry::*`) and reach the whole telemetry surface.

pub mod deadletter;
pub mod metrics;
pub mod streams;

// Re-exports so callers do not need to reach into submodules.
pub use deadletter::DeadLetter;
pub use metrics::{SwarmMetrics, Telemetry};
pub use streams::{fetch_since, stream_events, EventCursor};
