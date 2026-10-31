//! Watch rules: standing conditions the engine re-checks on every tick.
//!
//! The rule's type and the system-seeded defaults live in
//! [`phoenix_storage_surrealdb::proactive`](phoenix_storage_surrealdb::proactive) next to their table;
//! this module re-exports the vocabulary.

pub use phoenix_storage_surrealdb::proactive::{WatchMetric, WatchOp, WatchRule};
