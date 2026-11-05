//! The item card's types.
//!
//! The durable form — what the store writes and reads — lives in
//! [`phoenix_storage_surrealdb::proactive`](phoenix_storage_surrealdb::proactive), because the store owns
//! its schema and the one-time decision. This module re-exports the vocabulary the
//! rest of the engine and the API speak.

pub use phoenix_storage_surrealdb::proactive::{
    ItemStatus, ProactiveItem, Proposal, ProposalKind, Proposals, ReversibilityTier,
};
