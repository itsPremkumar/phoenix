//! The learning loop.
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! Phoenix's agent improves from its own completed turns. This crate holds the parts of
//! that loop that do not need the agent runtime:
//!
//! - [`nudge`] — the periodic reminders that make the agent consider persisting a memory
//!   or saving a skill;
//! - [`learn`] — the `/learn` prompt that turns an experience into a skill;
//! - [`curator`] — the skill curator: staleness, archiving, backups and rollback;
//! - [`ledger`] — the append-only record of every skill mutation;
//! - [`graph`] — the learning graph that shows what the agent has learned;
//! - [`store`] — the curated `MEMORY.md` / `USER.md` working set.
//!
//! The forked background review itself lives in `phoenix-agent`, because a fork is a
//! second agent run and needs the agent runtime. The boundary keeps this crate free of a
//! dependency cycle: `phoenix-agent` depends on `phoenix-learning`, never the other way.
//!
//! The behaviour is adapted from the Hermes Agent reference (MIT, © 2026 Nous Research).
//! See `THIRD_PARTY_NOTICES.md`.

pub mod curator;
pub mod graph;
pub mod learn;
pub mod ledger;
pub mod nudge;
mod plugin;
pub mod store;
mod workspace_graph;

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
