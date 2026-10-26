//! Memory lifecycle processes: how memory *changes* over time.
//!
//! * consolidation — background "dreaming" pass (merge/promote/expire → proposals)
//! * decay        — time-based relevance decay and expiration
//! * reconciliation — competing sources kept as uncertainty, not last-write-wins
//! * reinforcement — strengthen on use/acceptance
//! * forgetting    — soft/purge with derived-artifact cleanup
//! * proposal      — LLM-inferred facts held for approval

pub mod consolidation;
pub mod decay;
pub mod forgetting;
pub mod proposal;
pub mod reconciliation;
pub mod reinforcement;
