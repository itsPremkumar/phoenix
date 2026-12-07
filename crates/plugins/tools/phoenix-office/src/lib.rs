#![forbid(unsafe_code)]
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
