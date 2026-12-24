//! The SurrealDB implementation of the bot learning ledger repository.
//!
//! Every row lives in the external SurrealDB service behind a typed record and
//! every statement filters by `owner_id` and `bot_id`, so one bot's partition
//! is only reachable with that bot's id. Reads are ordered by record id: ids
//! come from [`phoenix_core::EventId`] (UUID v7), which sorts in creation
//! order, so no separate sequence column is needed for the proposal and
//! revision reads.
//!
//! Every state change is one `BEGIN TRANSACTION; ... COMMIT TRANSACTION;`
//! statement group (the pattern of the storage repositories), so a failure in
//! any statement rolls the whole transition back: a promotion can never leave
//! an advanced active pointer without its revision, or a promoted proposal
//! without its timeline entry.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use phoenix_core::EventId;
use phoenix_learning::{LearningProposal, LearningRevision, ProposalEvaluation, ProposalState};
use phoenix_storage_surrealdb::engine::{optional, value, Param};
use phoenix_storage_surrealdb::SurrealEngine;
use surrealdb::types::{RecordId, SurrealValue};

use super::repository::{BotLearningRepository, StoredProposal, TimelineEvent};

/// The state column's stored spelling, matching the domain serde names.
fn state_name(state: ProposalState) -> &'static str {
    match state {
        ProposalState::Pending => "pending",
        ProposalState::Evaluated => "evaluated",
        ProposalState::Rejected => "rejected",
        ProposalState::Promoted => "promoted",
    }
}

/// Parse the stored state; an unknown word is an error, never a default.
fn parse_state(raw: &str) -> Option<ProposalState> {
    match raw {
        "pending" => Some(ProposalState::Pending),
        "evaluated" => Some(ProposalState::Evaluated),
        "rejected" => Some(ProposalState::Rejected),
        "promoted" => Some(ProposalState::Promoted),
        _ => None,
    }
}

/// One stored proposal, as the repository reads it back.
#[derive(Debug, Clone, SurrealValue)]
struct ProposalRecord {
    bot_id: String,
    proposal_id: String,
    skill: String,
    body: String,
    state: String,
    score: Option<f64>,
    passed: Option<bool>,
    reasons: Option<String>,
    evidence: Option<String>,
    confidence: Option<f64>,
    salience: Option<f64>,
}

impl ProposalRecord {
    /// Rebuild the domain row; a corrupt state or a half-written evaluation is
    /// an error instead of a silently defaulted proposal.
    fn into_stored(self) -> Result<StoredProposal, String> {
        let state = parse_state(&self.state).ok_or_else(|| {
            format!(
                "stored proposal '{}' has unknown state '{}'",
                self.proposal_id, self.state
            )
        })?;
        let evaluation = match (self.score, self.passed) {
            (Some(score), Some(passed)) => Some(ProposalEvaluation {
                score,
                passed,
                notes: self.reasons.unwrap_or_default(),
            }),
            (None, None) => None,
            _ => {
                return Err(format!(
                    "stored proposal '{}' has an incomplete evaluation",
                    self.proposal_id
                ))
            }
        };
        Ok(StoredProposal {
            proposal: LearningProposal {
                id: self.proposal_id,
                bot_id: self.bot_id,
                skill: self.skill,
                body: self.body,
                state,
                evaluation,
            },
            evidence: self.evidence,
            confidence: self.confidence,
            salience: self.salience,
        })
    }
}

/// One stored revision, as the repository reads it back.
#[derive(Debug, Clone, SurrealValue)]
struct RevisionRecord {
    bot_id: String,
    revision_id: String,
    skill: String,
    version: i64,
    body: String,
    proposal_id: String,
    rolled_back_from: Option<i64>,
}

impl RevisionRecord {
    fn into_revision(self) -> Result<LearningRevision, String> {
        let version = u64::try_from(self.version)
            .map_err(|_| format!("stored revision version {} is negative", self.version))?;
        let rolled_back_from = match self.rolled_back_from {
            Some(raw) => Some(u64::try_from(raw).map_err(|_| {
                format!("stored revision rollback source {raw} is not a revision number")
            })?),
            None => None,
        };
        Ok(LearningRevision {
            id: self.revision_id,
            bot_id: self.bot_id,
            skill: self.skill,
            version,
            body: self.body,
            proposal_id: self.proposal_id,
            rolled_back_from,
        })
    }
}

/// The one active-revision row a skill has for a bot.
#[derive(Debug, Clone, SurrealValue)]
struct ActiveRecord {
    skill: String,
    version: i64,
}

/// One stored timeline entry, as the repository reads it back.
#[derive(Debug, Clone, SurrealValue)]
struct TimelineRecord {
    bot_id: String,
    actor: String,
    at: String,
    state: String,
    outcome: String,
    proposal_id: Option<String>,
    skill: Option<String>,
    revision: Option<i64>,
}

impl TimelineRecord {
    fn into_event(self) -> Result<TimelineEvent, String> {
        let revision = match self.revision {
            Some(raw) => Some(
                u64::try_from(raw)
                    .map_err(|_| format!("stored timeline revision {raw} is negative"))?,
            ),
            None => None,
        };
        Ok(TimelineEvent {
            bot_id: self.bot_id,
            actor: self.actor,
            at: self.at,
            state: self.state,
            outcome: self.outcome,
            proposal_id: self.proposal_id,
            skill: self.skill,
            revision,
        })
    }
}

/// Append one timeline row at the next per-bot sequence, inside the caller's
/// transaction. `$owner` and `$bot` are bound by the caller.
const TIMELINE_WRITE: &str = "LET $last_seq = (SELECT VALUE seq FROM bot_learning_timeline \
     WHERE owner_id = $owner AND bot_id = $bot ORDER BY seq DESC LIMIT 1); \
     LET $seq = ($last_seq[0] ?? 0) + 1; \
     CREATE $event_id SET owner_id = $owner, bot_id = $bot, seq = $seq, actor = $actor, \
     at = $at, state = $event_state, outcome = $outcome, proposal_id = $event_proposal, \
     skill = $event_skill, revision = $event_revision;";

/// The bot learning ledger over the external SurrealDB service.
#[derive(Clone)]
pub struct SurrealBotLearningRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealBotLearningRepository {
    /// A repository for one owner's partition of the shared store.
    #[must_use]
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    /// A fresh time-ordered record id for one ledger row.
    fn record(table: &str) -> RecordId {
        RecordId::new(table, EventId::new().simple())
    }

    /// The key of the one active-revision row a (bot, skill) pair owns.
    ///
    /// The key is a JSON tuple so no separator can collide when a bot id or a
    /// skill name itself contains it.
    fn active_key(&self, bot_id: &str, skill: &str) -> String {
        serde_json::json!([self.owner_id, bot_id, skill]).to_string()
    }

    fn owner(&self) -> surrealdb::types::Value {
        value(self.owner_id.clone())
    }

    /// The event columns shared by every transition, including the bot scope.
    fn event_params(event: &TimelineEvent) -> Result<Vec<Param>, String> {
        let revision = match event.revision {
            Some(raw) => Some(
                i64::try_from(raw)
                    .map_err(|_| format!("revision {raw} does not fit the stored range"))?,
            ),
            None => None,
        };
        Ok(vec![
            ("event_id", value(Self::record("bot_learning_timeline"))),
            ("bot", value(event.bot_id.clone())),
            ("actor", value(event.actor.clone())),
            ("at", value(event.at.clone())),
            ("event_state", value(event.state.clone())),
            ("outcome", value(event.outcome.clone())),
            ("event_proposal", optional(event.proposal_id.clone())),
            ("event_skill", optional(event.skill.clone())),
            ("event_revision", optional(revision)),
        ])
    }

    /// Run one transition's statement group, which must start with
    /// `BEGIN TRANSACTION;` and end with `COMMIT TRANSACTION;`.
    async fn commit(&self, statement: &str, params: Vec<Param>) -> Result<(), String> {
        self.engine
            .execute_with(statement, params)
            .await
            .map_err(|error| error.to_string())
    }
}

#[async_trait]
impl BotLearningRepository for SurrealBotLearningRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotLearningRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn commit_proposal(
        &self,
        proposal: &StoredProposal,
        event: TimelineEvent,
    ) -> Result<(), String> {
        let id = Self::record("bot_learning_proposal");
        let now = Utc::now().to_rfc3339();
        let evaluation = proposal.proposal.evaluation.as_ref();
        let statement = format!(
            "BEGIN TRANSACTION; \
             CREATE $id SET owner_id = $owner, bot_id = $bot, proposal_id = $proposal_id, \
             skill = $skill, body = $body, state = $state, score = $score, \
             passed = $passed, reasons = $reasons, evidence = $evidence, \
             confidence = $confidence, salience = $salience, created_at = $now, \
             updated_at = $now; \
             {TIMELINE_WRITE} \
             COMMIT TRANSACTION;"
        );
        let mut params = Self::event_params(&event)?;
        params.extend([
            ("id", value(id)),
            ("owner", self.owner()),
            ("proposal_id", value(proposal.proposal.id.clone())),
            ("skill", value(proposal.proposal.skill.clone())),
            ("body", value(proposal.proposal.body.clone())),
            (
                "state",
                value(state_name(proposal.proposal.state).to_string()),
            ),
            ("score", optional(evaluation.map(|row| row.score))),
            ("passed", optional(evaluation.map(|row| row.passed))),
            ("reasons", optional(evaluation.map(|row| row.notes.clone()))),
            ("evidence", optional(proposal.evidence.clone())),
            ("confidence", optional(proposal.confidence)),
            ("salience", optional(proposal.salience)),
            ("now", value(now)),
        ]);
        self.commit(&statement, params).await
    }

    async fn commit_evaluation(
        &self,
        proposal: &StoredProposal,
        event: TimelineEvent,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let evaluation = proposal.proposal.evaluation.as_ref();
        let statement = format!(
            "BEGIN TRANSACTION; \
             LET $updated = UPDATE bot_learning_proposal SET state = $state, score = $score, \
             passed = $passed, reasons = $reasons, evidence = $evidence, \
             confidence = $confidence, salience = $salience, updated_at = $now \
             WHERE owner_id = $owner AND bot_id = $bot AND proposal_id = $proposal_id \
             RETURN AFTER; \
             IF array::len($updated) = 0 {{ THROW 'the proposal is not in this bot partition'; }}; \
             {TIMELINE_WRITE} \
             COMMIT TRANSACTION;"
        );
        let mut params = Self::event_params(&event)?;
        params.extend([
            ("owner", self.owner()),
            ("proposal_id", value(proposal.proposal.id.clone())),
            (
                "state",
                value(state_name(proposal.proposal.state).to_string()),
            ),
            ("score", optional(evaluation.map(|row| row.score))),
            ("passed", optional(evaluation.map(|row| row.passed))),
            ("reasons", optional(evaluation.map(|row| row.notes.clone()))),
            ("evidence", optional(proposal.evidence.clone())),
            ("confidence", optional(proposal.confidence)),
            ("salience", optional(proposal.salience)),
            ("now", value(now)),
        ]);
        self.commit(&statement, params).await
    }

    async fn commit_promotion(
        &self,
        revision: &LearningRevision,
        event: TimelineEvent,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let version = i64::try_from(revision.version).map_err(|_| {
            format!(
                "revision {} does not fit the stored range",
                revision.version
            )
        })?;
        let rolled_back_from = match revision.rolled_back_from {
            Some(raw) => Some(
                i64::try_from(raw)
                    .map_err(|_| format!("revision {raw} does not fit the stored range"))?,
            ),
            None => None,
        };
        let statement = format!(
            "BEGIN TRANSACTION; \
             CREATE $id SET owner_id = $owner, bot_id = $bot, revision_id = $revision_id, \
             skill = $skill, version = $version, body = $body, proposal_id = $revision_proposal, \
             rolled_back_from = $rolled_back_from, created_at = $now; \
             UPSERT type::record('bot_learning_active', $key) SET owner_id = $owner, \
             bot_id = $bot, skill = $skill, version = $version, updated_at = $now; \
             LET $updated = UPDATE bot_learning_proposal SET state = 'promoted', \
             updated_at = $now WHERE owner_id = $owner AND bot_id = $bot \
             AND proposal_id = $revision_proposal RETURN AFTER; \
             IF array::len($updated) = 0 {{ THROW 'the promoted proposal is not in this bot partition'; }}; \
             {TIMELINE_WRITE} \
             COMMIT TRANSACTION;"
        );
        let mut params = Self::event_params(&event)?;
        params.extend([
            ("id", value(Self::record("bot_learning_revision"))),
            ("owner", self.owner()),
            ("revision_id", value(revision.id.clone())),
            ("revision_proposal", value(revision.proposal_id.clone())),
            ("skill", value(revision.skill.clone())),
            ("version", value(version)),
            ("body", value(revision.body.clone())),
            ("rolled_back_from", optional(rolled_back_from)),
            (
                "key",
                value(self.active_key(&revision.bot_id, &revision.skill)),
            ),
            ("now", value(now)),
        ]);
        self.commit(&statement, params).await
    }

    async fn commit_rollback(
        &self,
        revision: &LearningRevision,
        event: TimelineEvent,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let version = i64::try_from(revision.version).map_err(|_| {
            format!(
                "revision {} does not fit the stored range",
                revision.version
            )
        })?;
        let rolled_back_from = match revision.rolled_back_from {
            Some(raw) => Some(
                i64::try_from(raw)
                    .map_err(|_| format!("revision {raw} does not fit the stored range"))?,
            ),
            None => None,
        };
        let statement = format!(
            "BEGIN TRANSACTION; \
             CREATE $id SET owner_id = $owner, bot_id = $bot, revision_id = $revision_id, \
             skill = $skill, version = $version, body = $body, proposal_id = $revision_proposal, \
             rolled_back_from = $rolled_back_from, created_at = $now; \
             UPSERT type::record('bot_learning_active', $key) SET owner_id = $owner, \
             bot_id = $bot, skill = $skill, version = $version, updated_at = $now; \
             {TIMELINE_WRITE} \
             COMMIT TRANSACTION;"
        );
        let mut params = Self::event_params(&event)?;
        params.extend([
            ("id", value(Self::record("bot_learning_revision"))),
            ("owner", self.owner()),
            ("revision_id", value(revision.id.clone())),
            ("revision_proposal", value(revision.proposal_id.clone())),
            ("skill", value(revision.skill.clone())),
            ("version", value(version)),
            ("body", value(revision.body.clone())),
            ("rolled_back_from", optional(rolled_back_from)),
            (
                "key",
                value(self.active_key(&revision.bot_id, &revision.skill)),
            ),
            ("now", value(now)),
        ]);
        self.commit(&statement, params).await
    }

    async fn list_proposals(&self, bot_id: &str) -> Result<Vec<StoredProposal>, String> {
        let rows: Vec<ProposalRecord> = self
            .engine
            .query_with(
                "SELECT bot_id, proposal_id, skill, body, state, score, passed, reasons, \
                 evidence, confidence, salience FROM bot_learning_proposal \
                 WHERE owner_id = $owner AND bot_id = $bot ORDER BY id ASC;",
                vec![
                    ("owner", self.owner()),
                    ("bot", value(bot_id.trim().to_string())),
                ],
            )
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter().map(ProposalRecord::into_stored).collect()
    }

    async fn get_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
    ) -> Result<Option<StoredProposal>, String> {
        let rows: Vec<ProposalRecord> = self
            .engine
            .query_with(
                "SELECT bot_id, proposal_id, skill, body, state, score, passed, reasons, \
                 evidence, confidence, salience FROM bot_learning_proposal \
                 WHERE owner_id = $owner AND bot_id = $bot AND proposal_id = $proposal LIMIT 1;",
                vec![
                    ("owner", self.owner()),
                    ("bot", value(bot_id.trim().to_string())),
                    ("proposal", value(proposal_id.to_string())),
                ],
            )
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter()
            .next()
            .map(ProposalRecord::into_stored)
            .transpose()
    }

    async fn list_revisions(&self, bot_id: &str) -> Result<Vec<LearningRevision>, String> {
        let rows: Vec<RevisionRecord> = self
            .engine
            .query_with(
                "SELECT bot_id, revision_id, skill, version, body, proposal_id, \
                 rolled_back_from FROM bot_learning_revision \
                 WHERE owner_id = $owner AND bot_id = $bot ORDER BY id ASC;",
                vec![
                    ("owner", self.owner()),
                    ("bot", value(bot_id.trim().to_string())),
                ],
            )
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter()
            .map(RevisionRecord::into_revision)
            .collect()
    }

    async fn get_revision(
        &self,
        bot_id: &str,
        skill: &str,
        version: u64,
    ) -> Result<Option<LearningRevision>, String> {
        let version = i64::try_from(version)
            .map_err(|_| format!("revision {version} does not fit the stored range"))?;
        let rows: Vec<RevisionRecord> = self
            .engine
            .query_with(
                "SELECT bot_id, revision_id, skill, version, body, proposal_id, \
                 rolled_back_from FROM bot_learning_revision \
                 WHERE owner_id = $owner AND bot_id = $bot AND skill = $skill \
                 AND version = $version LIMIT 1;",
                vec![
                    ("owner", self.owner()),
                    ("bot", value(bot_id.trim().to_string())),
                    ("skill", value(skill.to_string())),
                    ("version", value(version)),
                ],
            )
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter()
            .next()
            .map(RevisionRecord::into_revision)
            .transpose()
    }

    async fn active_revisions(&self, bot_id: &str) -> Result<BTreeMap<String, u64>, String> {
        let rows: Vec<ActiveRecord> = self
            .engine
            .query_with(
                "SELECT skill, version FROM bot_learning_active \
                 WHERE owner_id = $owner AND bot_id = $bot;",
                vec![
                    ("owner", self.owner()),
                    ("bot", value(bot_id.trim().to_string())),
                ],
            )
            .await
            .map_err(|error| error.to_string())?;
        let mut active = BTreeMap::new();
        for row in rows {
            let version = u64::try_from(row.version).map_err(|_| {
                format!(
                    "stored active revision {} of '{}' is negative",
                    row.version, row.skill
                )
            })?;
            active.insert(row.skill, version);
        }
        Ok(active)
    }

    async fn list_timeline(
        &self,
        bot_id: &str,
        limit: Option<usize>,
    ) -> Result<Vec<TimelineEvent>, String> {
        let bot = bot_id.trim().to_string();
        let rows: Vec<TimelineRecord> = match limit {
            Some(limit) => {
                let limit = i64::try_from(limit).unwrap_or(i64::MAX);
                let mut rows: Vec<TimelineRecord> = self
                    .engine
                    .query_with(
                        "SELECT bot_id, actor, at, state, outcome, proposal_id, skill, revision \
                         FROM bot_learning_timeline WHERE owner_id = $owner AND bot_id = $bot \
                         ORDER BY seq DESC LIMIT $limit;",
                        vec![
                            ("owner", self.owner()),
                            ("bot", value(bot)),
                            ("limit", value(limit)),
                        ],
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                rows.reverse();
                rows
            }
            None => self
                .engine
                .query_with(
                    "SELECT bot_id, actor, at, state, outcome, proposal_id, skill, revision \
                     FROM bot_learning_timeline WHERE owner_id = $owner AND bot_id = $bot \
                     ORDER BY seq ASC;",
                    vec![("owner", self.owner()), ("bot", value(bot))],
                )
                .await
                .map_err(|error| error.to_string())?,
        };
        rows.into_iter().map(TimelineRecord::into_event).collect()
    }
}
