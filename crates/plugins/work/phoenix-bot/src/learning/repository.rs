//! The durable bot learning ledger's repository contract.
//!
//! The learning ledger keeps one partition per bot: proposals with their
//! route-level metadata, the revisions a promotion or rollback produced, the
//! active revision per skill, and the transition timeline the Learning tab
//! renders. Every row is owned by one bot, so a lookup that carries the wrong
//! bot id can never see another bot's row.
//!
//! The contract is deliberately storage-shaped: the hub owns the transitions
//! and this repository only creates, lists, reads and updates rows. The
//! SurrealDB implementation lives in [`super::surrealdb`].

use std::collections::BTreeMap;

use async_trait::async_trait;
use phoenix_learning::{LearningProposal, LearningRevision};
use serde::Serialize;

/// One proposal as the ledger stored it, plus the metadata the routes show.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredProposal {
    /// The learning domain row: id, bot, skill, body, state and evaluation.
    pub proposal: LearningProposal,
    /// Free-form evidence recorded at propose time.
    pub evidence: Option<String>,
    /// Proposer confidence, when the request carried one.
    pub confidence: Option<f64>,
    /// Proposer salience, when the request carried one.
    pub salience: Option<f64>,
}

/// One entry of a bot's learning timeline, as the Learning tab renders it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimelineEvent {
    /// The bot whose partition owns this entry.
    pub bot_id: String,
    /// Who caused the transition.
    pub actor: String,
    /// When it happened, as an RFC 3339 timestamp.
    pub at: String,
    /// The transition: `proposed`, `evaluated`, `rejected`, `promoted` or
    /// `rolled_back`.
    pub state: String,
    /// The human-readable result.
    pub outcome: String,
    /// The proposal the transition addressed, when it addressed one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
    /// The skill the transition addressed, when it addressed one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// The revision the transition produced, when it produced one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

impl TimelineEvent {
    /// A timeline entry for one transition.
    #[must_use]
    pub fn new(bot_id: &str, actor: &str, state: &str, outcome: String) -> Self {
        Self {
            bot_id: bot_id.to_string(),
            actor: actor.to_string(),
            at: chrono::Utc::now().to_rfc3339(),
            state: state.to_string(),
            outcome,
            proposal_id: None,
            skill: None,
            revision: None,
        }
    }

    /// Attach the proposal the transition addressed.
    #[must_use]
    pub fn with_proposal(mut self, proposal_id: &str) -> Self {
        self.proposal_id = Some(proposal_id.to_string());
        self
    }

    /// Attach the skill the transition addressed.
    #[must_use]
    pub fn with_skill(mut self, skill: &str) -> Self {
        self.skill = Some(skill.to_string());
        self
    }

    /// Attach the revision the transition produced.
    #[must_use]
    pub fn with_revision(mut self, revision: u64) -> Self {
        self.revision = Some(revision);
        self
    }
}

/// Durable storage for one bot learning ledger.
///
/// Every method is scoped to one bot id: implementations must filter by it, so
/// a row created under one bot is never returned for another. Methods return
/// `String` errors, the plugin storage convention; the route layer maps them to
/// a typed HTTP failure instead of pretending the read was empty.
///
/// Reads are separate calls; every state change is one `commit_*` call whose
/// writes happen in a single transaction, so a failed transition leaves no
/// half-state (a revision without its proposal flip, a timeline entry without
/// its revision, ...).
#[async_trait]
pub trait BotLearningRepository: Send + Sync {
    /// Return a repository view restricted to one authenticated owner.
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn BotLearningRepository>;

    /// Persist a new proposal and its timeline entry, atomically.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot write, or when the bot already owns a
    /// proposal with the same id.
    async fn commit_proposal(
        &self,
        proposal: &StoredProposal,
        event: TimelineEvent,
    ) -> Result<(), String>;

    /// Persist an evaluation (state, verdict, metadata) and its timeline
    /// entry, atomically.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot write, or when the proposal is no longer in
    /// `bot_id`'s partition.
    async fn commit_evaluation(
        &self,
        proposal: &StoredProposal,
        event: TimelineEvent,
    ) -> Result<(), String>;

    /// Persist a promotion: the revision, the advanced active pointer, the
    /// promoted proposal state and the timeline entry, atomically.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot write, or when the bot already owns the
    /// same skill version.
    async fn commit_promotion(
        &self,
        revision: &LearningRevision,
        event: TimelineEvent,
    ) -> Result<(), String>;

    /// Persist a rollback: the new revision, the advanced active pointer and
    /// the timeline entry, atomically.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot write, or when the bot already owns the
    /// same skill version.
    async fn commit_rollback(
        &self,
        revision: &LearningRevision,
        event: TimelineEvent,
    ) -> Result<(), String>;

    /// Every proposal in `bot_id`'s partition, oldest first.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot read.
    async fn list_proposals(&self, bot_id: &str) -> Result<Vec<StoredProposal>, String>;

    /// One proposal inside `bot_id`'s partition, or `None`.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot read.
    async fn get_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
    ) -> Result<Option<StoredProposal>, String>;

    /// Every revision in `bot_id`'s partition, oldest first.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot read.
    async fn list_revisions(&self, bot_id: &str) -> Result<Vec<LearningRevision>, String>;

    /// One revision of `skill` at `version` inside `bot_id`'s partition.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot read.
    async fn get_revision(
        &self,
        bot_id: &str,
        skill: &str,
        version: u64,
    ) -> Result<Option<LearningRevision>, String>;

    /// The active revision per skill in `bot_id`'s partition.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot read.
    async fn active_revisions(&self, bot_id: &str) -> Result<BTreeMap<String, u64>, String>;

    /// The newest `limit` entries of `bot_id`'s timeline, oldest first;
    /// `None` returns the whole timeline.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot read.
    async fn list_timeline(
        &self,
        bot_id: &str,
        limit: Option<usize>,
    ) -> Result<Vec<TimelineEvent>, String>;
}
