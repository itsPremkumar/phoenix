//! Proposal: model-inferred facts are held in `Proposed` state and require an
//! explicit human/agent approval before becoming `Active`.
mod plugin;
mod process;

pub use plugin::ProposalPlugin;
pub use process::ProposalProcess;
