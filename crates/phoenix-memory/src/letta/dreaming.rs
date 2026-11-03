//! Dreaming: the agent's own consolidation pass.
//!
//! Phoenix's memory already *consolidates*: it expires what is stale, merges what
//! is duplicated and promotes what has been reinforced. What it does not do is
//! **reflect** — to read the recent conversations and decide what they *mean*.
//!
//! Dreaming is that pass. It runs in the background, it does not interrupt the
//! operator, and it does not change anything by itself. It *proposes*. A proposal
//! becomes a memory only when it is applied, and applying it is a separate,
//! deliberate act.
//!
//! # Why proposals rather than writes
//!
//! A consolidation pass that writes directly can destroy a good memory with a
//! confident bad one, and the operator has no way to see it happen. A pass that
//! proposes can be wrong in a way that is *visible*.
//!
//! When the operator turns on **review before apply**, the proposals go through a
//! second pass: a reviewer reads them and revises them, and only the revised
//! proposal is offered. That costs more tokens and asks for no approval — the
//! trade is deliberate, because a review that asks the operator for a decision on
//! every dream is a review that will be rubber-stamped.
//!
//! # When it runs
//!
//! | Trigger | When |
//! |---|---|
//! | `steps` | After a number of completed assistant steps. The counter is per conversation, and it counts *steps*, not turns: a turn that used six tools is still one turn but six steps of work. |
//! | `compaction` | When the context is compacted. The moment the agent loses its own recent detail is the moment it is most likely to have learned something worth keeping. |
//! | `scheduled` | On a timer, through the automation scheduler. |
//! | `manual` | When a person asks for it. |
//!
//! The trigger counter increments on **completed assistant steps** only. A user
//! message is not a step, a tool call is not a step, and an interrupted turn is
//! not a step: an interrupted turn is the one most likely to be a false start, and
//! a memory built on a false start is a memory that is wrong.

use serde::{Deserialize, Serialize};

use crate::letta::error::LettaResult;
use crate::letta::schema::{DREAM_PROPOSAL_TABLE, DREAM_RUN_TABLE};
use crate::letta::store::LettaStore;

/// What made a dream run happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamTrigger {
    /// A number of assistant steps was reached.
    Steps,
    /// The conversation was compacted.
    Compaction,
    /// The scheduler asked for it.
    Scheduled,
    /// A person asked for it.
    Manual,
}

impl DreamTrigger {
    /// The trigger's name.
    pub fn as_str(self) -> &'static str {
        match self {
            DreamTrigger::Steps => "steps",
            DreamTrigger::Compaction => "compaction",
            DreamTrigger::Scheduled => "scheduled",
            DreamTrigger::Manual => "manual",
        }
    }

    /// Parse a trigger name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "steps" => Some(DreamTrigger::Steps),
            "compaction" => Some(DreamTrigger::Compaction),
            "scheduled" => Some(DreamTrigger::Scheduled),
            "manual" => Some(DreamTrigger::Manual),
            _ => None,
        }
    }
}

/// When dreaming runs, and how much it may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamSettings {
    /// Whether dreaming runs at all.
    pub enabled: bool,
    /// What makes it run.
    pub trigger: DreamTrigger,
    /// How many assistant steps trigger a dream, when the trigger is `steps`.
    pub interval_steps: u32,
    /// Whether a compaction triggers a dream.
    pub on_compaction: bool,
    /// Whether the proposals are reviewed before they are offered.
    pub review_before_apply: bool,
    /// The most proposals one run may produce.
    pub max_proposals: usize,
    /// The scope the dream works in.
    pub scope: String,
}

impl Default for DreamSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger: DreamTrigger::Steps,
            interval_steps: 20,
            on_compaction: true,
            review_before_apply: true,
            max_proposals: 16,
            scope: "workspace".to_string(),
        }
    }
}

/// The state of a dream run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamState {
    /// The run is going.
    Running,
    /// The run finished and produced proposals.
    Proposed,
    /// The run finished and produced nothing.
    Nothing,
    /// The run failed.
    Failed,
    /// Every proposal was applied.
    Applied,
    /// Every proposal was rejected.
    Rejected,
}

impl DreamState {
    /// The state's name.
    pub fn as_str(self) -> &'static str {
        match self {
            DreamState::Running => "running",
            DreamState::Proposed => "proposed",
            DreamState::Nothing => "nothing",
            DreamState::Failed => "failed",
            DreamState::Applied => "applied",
            DreamState::Rejected => "rejected",
        }
    }

    /// Whether the run is over.
    pub fn is_terminal(self) -> bool {
        !matches!(self, DreamState::Running)
    }
}

/// The state of a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    /// Offered, not yet decided.
    Proposed,
    /// Applied to a memory block.
    Applied,
    /// Rejected.
    Rejected,
    /// Reviewed and rewritten by a second pass.
    Revised,
}

impl ProposalState {
    /// The state's name.
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalState::Proposed => "proposed",
            ProposalState::Applied => "applied",
            ProposalState::Rejected => "rejected",
            ProposalState::Revised => "revised",
        }
    }
}

/// A dream run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DreamRun {
    /// The run's identifier.
    pub run_id: String,
    /// What made it run.
    pub trigger: String,
    /// Its state.
    pub state: String,
    /// The scope.
    pub scope: String,
    /// The owner.
    pub owner_id: String,
    /// What the dream concluded.
    pub summary: Option<String>,
    /// How many steps it took.
    pub steps: Option<i64>,
    /// Where the transcript it read is.
    pub transcript_ref: Option<String>,
    /// When it started.
    pub started_at: String,
    /// When it finished.
    pub finished_at: Option<String>,
}

/// A proposal a dream run produced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DreamProposal {
    /// The proposal's identifier.
    pub proposal_id: String,
    /// The run that produced it.
    pub run_id: String,
    /// What kind of change it is: `block`, `update` or `forget`.
    pub kind: String,
    /// The memory block it touches.
    pub label: String,
    /// The text it proposes.
    pub value: String,
    /// Why it is proposing this.
    pub reason: String,
    /// Its state.
    pub state: String,
    /// The owner.
    pub owner_id: String,
    /// The scope.
    pub scope: String,
    /// When it was proposed.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
}

/// The counter that decides when a dream is due.
///
/// The counter is per conversation, and it counts completed assistant steps. A
/// dream resets it, so the interval is between dreams and not a rate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DreamCounter {
    steps: u32,
}

impl DreamCounter {
    /// The counter's value.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// Record a completed assistant step.
    pub fn record_step(&mut self) {
        self.steps = self.steps.saturating_add(1);
    }

    /// Reset the counter, which is what a finished dream does.
    pub fn reset(&mut self) {
        self.steps = 0;
    }

    /// Whether a dream is due under these settings.
    ///
    /// A dream is due when it is enabled and either the step interval has been
    /// reached or a compaction is being reported and the settings ask for it.
    pub fn is_due(&self, settings: &DreamSettings, compaction: bool) -> bool {
        if !settings.enabled {
            return false;
        }
        if compaction && settings.on_compaction {
            return true;
        }
        if settings.trigger == DreamTrigger::Steps {
            return self.steps >= settings.interval_steps.max(1);
        }
        false
    }
}

/// The store of dream runs and their proposals.
#[derive(Clone)]
pub struct DreamStore {
    store: LettaStore,
}

impl DreamStore {
    /// Open the store.
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    /// The store underneath.
    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    /// Start a run.
    pub async fn start(
        &self,
        owner_id: &str,
        scope: &str,
        trigger: DreamTrigger,
    ) -> LettaResult<DreamRun> {
        let run_id = uuid::Uuid::new_v4().to_string();
        let run = DreamRun {
            run_id: run_id.clone(),
            trigger: trigger.as_str().to_string(),
            state: DreamState::Running.as_str().to_string(),
            scope: scope.to_string(),
            owner_id: owner_id.to_string(),
            summary: None,
            steps: None,
            transcript_ref: None,
            started_at: crate::letta::time::now(),
            finished_at: None,
        };
        let key = crate::letta::blocks::block_key(owner_id, scope, &run_id);
        let body = serde_json::json!({
            "run_id": run.run_id,
            "trigger": run.trigger,
            "state": run.state,
            "scope": run.scope,
            "owner_id": run.owner_id,
            "summary": run.summary,
            "steps": run.steps,
            "transcript_ref": run.transcript_ref,
            "started_at": run.started_at,
            "finished_at": run.finished_at,
        });
        self.store
            .engine()
            .upsert(DREAM_RUN_TABLE, &key, body)
            .await?;
        Ok(run)
    }

    /// Finish a run.
    pub async fn finish(
        &self,
        owner_id: &str,
        scope: &str,
        run_id: &str,
        state: DreamState,
        summary: Option<&str>,
        steps: Option<i64>,
    ) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, run_id);
        let body = serde_json::json!({
            "state": state.as_str(),
            "summary": summary,
            "steps": steps,
            "finished_at": crate::letta::time::now(),
        });
        self.store
            .engine()
            .upsert(DREAM_RUN_TABLE, &key, body)
            .await
    }

    /// The runs, newest first.
    pub async fn runs(
        &self,
        owner_id: &str,
        scope: &str,
        limit: usize,
    ) -> LettaResult<Vec<DreamRun>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM dream_run \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY started_at DESC LIMIT $limit;",
                serde_json::json!({
                    "owner": owner_id,
                    "scope": scope,
                    "limit": limit.clamp(1, 256) as i64,
                }),
            )
            .await
    }

    /// Propose a change.
    pub async fn propose(
        &self,
        owner_id: &str,
        scope: &str,
        run_id: &str,
        kind: &str,
        label: &str,
        value: &str,
        reason: &str,
    ) -> LettaResult<DreamProposal> {
        let proposal_id = uuid::Uuid::new_v4().to_string();
        let proposal = DreamProposal {
            proposal_id: proposal_id.clone(),
            run_id: run_id.to_string(),
            kind: kind.to_string(),
            label: label.to_string(),
            value: value.to_string(),
            reason: reason.to_string(),
            state: ProposalState::Proposed.as_str().to_string(),
            owner_id: owner_id.to_string(),
            scope: scope.to_string(),
            created_at: crate::letta::time::now(),
            updated_at: crate::letta::time::now(),
        };
        let key = crate::letta::blocks::block_key(owner_id, scope, &proposal_id);
        let body = serde_json::json!({
            "proposal_id": proposal.proposal_id,
            "run_id": proposal.run_id,
            "kind": proposal.kind,
            "label": proposal.label,
            "value": proposal.value,
            "reason": proposal.reason,
            "state": proposal.state,
            "owner_id": proposal.owner_id,
            "scope": proposal.scope,
            "created_at": proposal.created_at,
            "updated_at": proposal.updated_at,
        });
        self.store
            .engine()
            .upsert(DREAM_PROPOSAL_TABLE, &key, body)
            .await?;
        Ok(proposal)
    }

    /// The proposals, newest first.
    pub async fn proposals(
        &self,
        owner_id: &str,
        scope: &str,
        state: Option<ProposalState>,
        limit: usize,
    ) -> LettaResult<Vec<DreamProposal>> {
        self.store
            .engine()
            .query_with(
                "SELECT * FROM dream_proposal \
                 WHERE owner_id = $owner AND scope = $scope \
                   AND ($state IS NONE OR state = $state) \
                 ORDER BY created_at DESC LIMIT $limit;",
                serde_json::json!({
                    "owner": owner_id,
                    "scope": scope,
                    "state": state.map(|value| value.as_str().to_string()),
                    "limit": limit.clamp(1, 256) as i64,
                }),
            )
            .await
    }

    /// Decide a proposal.
    pub async fn decide(
        &self,
        owner_id: &str,
        scope: &str,
        proposal_id: &str,
        state: ProposalState,
    ) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, proposal_id);
        let body = serde_json::json!({
            "state": state.as_str(),
            "updated_at": crate::letta::time::now(),
        });
        self.store
            .engine()
            .upsert(DREAM_PROPOSAL_TABLE, &key, body)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dream_is_not_due_while_it_is_off() {
        let mut settings = DreamSettings::default();
        settings.enabled = false;
        let counter = DreamCounter { steps: 1_000 };
        assert!(!counter.is_due(&settings, false));
    }

    #[test]
    fn a_dream_is_due_after_the_step_interval() {
        let mut settings = DreamSettings::default();
        settings.enabled = true;
        settings.trigger = DreamTrigger::Steps;
        settings.interval_steps = 3;
        let mut counter = DreamCounter::default();
        assert!(!counter.is_due(&settings, false));
        counter.record_step();
        assert!(!counter.is_due(&settings, false));
        counter.record_step();
        counter.record_step();
        assert!(counter.is_due(&settings, false));
    }

    #[test]
    fn a_compaction_triggers_a_dream_when_it_is_asked_for() {
        let mut settings = DreamSettings::default();
        settings.enabled = true;
        settings.on_compaction = true;
        let counter = DreamCounter::default();
        assert!(counter.is_due(&settings, true));

        settings.on_compaction = false;
        assert!(!counter.is_due(&settings, true));
    }

    #[test]
    fn a_finished_dream_resets_the_counter() {
        let mut counter = DreamCounter::default();
        counter.record_step();
        counter.record_step();
        assert_eq!(counter.steps(), 2);
        counter.reset();
        assert_eq!(counter.steps(), 0);
    }

    #[test]
    fn a_trigger_round_trips() {
        for trigger in [
            DreamTrigger::Steps,
            DreamTrigger::Compaction,
            DreamTrigger::Scheduled,
            DreamTrigger::Manual,
        ] {
            assert_eq!(DreamTrigger::parse(trigger.as_str()), Some(trigger));
        }
        assert_eq!(DreamTrigger::parse("nonsense"), None);
    }
}
