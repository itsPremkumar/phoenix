#![forbid(unsafe_code)]

pub mod bot_ledger;
pub mod curator;
pub mod graph;
pub mod learn;
pub mod ledger;
pub mod nudge;
mod plugin;
pub mod store;
mod workspace_graph;

pub use bot_ledger::{
    BotLearningLedger, BotLedgerError, LearningProposal, LearningRevision, ProposalEvaluation,
    ProposalState,
};
pub use curator::{Curator, CuratorConfig, CuratorError, CuratorReport, SkillState};
pub use graph::{
    build_learning_graph, LearningEdge, LearningGraph, LearningNode, MemoryCard, NodeKind,
    SkillCard,
};
pub use learn::{build_learn_prompt, AUTHORING_STANDARDS, REVIEW_CHECKLIST, SOURCE_HYGIENE};
pub use ledger::{content_hash, LedgerEntry, LedgerError, SkillLedger};
pub use nudge::{hydrate, tick, NudgeConfig, NudgeDecision, NudgeState};
pub use plugin::LearningGraphPlugin;
pub use store::{MemoryStore, MemoryStoreError, StoreTarget};
pub use workspace_graph::from_workspace as workspace_learning_graph;
