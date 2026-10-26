//! The item card's types.
//!
//! The durable form — what the store writes and reads — lives in
//! [`phoenix_storage::proactive`](phoenix_storage::proactive), because the store owns
//! its schema and the one-time decision. This module re-exports the vocabulary the
//! rest of the engine and the API speak.

pub use phoenix_storage::proactive::{
    ItemStatus, Proposal, ProposalKind, Proposals, ProactiveItem, ReversibilityTier,
};
