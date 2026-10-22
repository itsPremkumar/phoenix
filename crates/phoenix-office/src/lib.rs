//! The office domain: the knowledge-work records Phoenix keeps for an operator.
//!
//! An agent platform that only runs tasks is a tool. An agent platform that also *keeps
//! track of what matters* is an assistant. The office domain is that bookkeeping, and it
//! is deliberately small and file-based so that a person can read it, diff it, and delete
//! it without Phoenix's help.
//!
//! The pieces:
//!
//! * [`layout`] — the workspace convention every record lives at.
//! * [`record`] — commitments, decisions, technical debt and parked ideas.
//! * [`signal`] — obligations noticed in conversation, waiting to be triaged.
//! * [`claim`] — the write-before-claim postcondition.
//!
//! Nothing here decides anything. A commitment is not a commitment because this crate
//! says so; it is a commitment because somebody wrote it down, and a human can read it
//! and disagree.

pub mod claim;
pub mod frontmatter;
pub mod layout;
pub mod record;
pub mod signal;

pub use claim::{contains_confirmation, unfulfilled_confirmation, Claim, ClaimLedger};
pub use frontmatter::Document;
pub use layout::{slugify, LayoutError, OfficeLayout};
pub use record::{
    Commitment, CommitmentStatus, DebtCategory, DebtRecord, DebtSeverity, Decision, ParkedIdea,
    Relevance, ResolutionPath, Urgency,
};
pub use signal::{ObligationType, Signal, SignalDestination, SignalImmediacy};
