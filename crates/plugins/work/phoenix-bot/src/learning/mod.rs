//! Durable bot learning: the ledger repository contract and its store.
//!
//! The hub in the evolution API keeps its public route shapes; this module owns
//! where its rows live. [`repository::BotLearningRepository`] is the storage
//! contract (proposals, revisions, active revisions and the timeline, all
//! scoped to one bot), and [`surrealdb::SurrealBotLearningRepository`] is the
//! external-SurrealDB implementation.

pub mod repository;
pub mod surrealdb;

pub use repository::{BotLearningRepository, StoredProposal, TimelineEvent};
pub use surrealdb::SurrealBotLearningRepository;
