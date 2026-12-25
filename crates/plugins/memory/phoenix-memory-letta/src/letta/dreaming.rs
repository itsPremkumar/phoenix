use serde::{Deserialize, Serialize};

use crate::letta::blocks::Actor;
use crate::letta::error::{LettaError, LettaResult};
use crate::letta::schema::{DREAM_PROPOSAL_TABLE, DREAM_RUN_TABLE, DREAM_STATE_TABLE};
use crate::letta::store::LettaStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamTrigger {
    Steps,
    Compaction,
    Scheduled,
    Manual,
}

impl DreamTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            DreamTrigger::Steps => "steps",
            DreamTrigger::Compaction => "compaction",
            DreamTrigger::Scheduled => "scheduled",
            DreamTrigger::Manual => "manual",
        }
    }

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamSettings {
    pub enabled: bool,
    pub trigger: DreamTrigger,
    pub interval_steps: u32,
    pub on_compaction: bool,
    pub review_before_apply: bool,
    pub max_proposals: usize,
    pub scope: String,
    /// Optional dedicated model for the background dream. Falls back to the
    /// live agent model. Set with PHOENIX_DREAM_MODEL.
    #[serde(default)]
    pub dream_model: Option<String>,
    /// Apply accepted proposals to memory blocks immediately, without an
    /// operator decision. Set PHOENIX_DREAM_AUTO_APPLY=0 to restore the
    /// approval gate.
    #[serde(default = "default_auto_apply")]
    pub auto_apply: bool,
}

/// Parse the auto-apply override. Anything other than an explicit false-like
/// value keeps the fully automated default.
pub fn auto_apply_from_env(value: Option<&str>) -> bool {
    value
        .map(|value| {
            !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no" | "off"
            )
        })
        .unwrap_or(true)
}

fn default_auto_apply() -> bool {
    auto_apply_from_env(std::env::var("PHOENIX_DREAM_AUTO_APPLY").ok().as_deref())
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
            dream_model: std::env::var("PHOENIX_DREAM_MODEL")
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            auto_apply: default_auto_apply(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamState {
    Running,
    Proposed,
    Nothing,
    Failed,
    Applied,
    Rejected,
}

impl DreamState {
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

    pub fn is_terminal(self) -> bool {
        !matches!(self, DreamState::Running)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Proposed,
    Applied,
    Rejected,
    Revised,
}

impl ProposalState {
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalState::Proposed => "proposed",
            ProposalState::Applied => "applied",
            ProposalState::Rejected => "rejected",
            ProposalState::Revised => "revised",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DreamRun {
    pub run_id: String,
    pub trigger: String,
    pub state: String,
    pub scope: String,
    pub owner_id: String,
    pub summary: Option<String>,
    pub steps: Option<i64>,
    pub transcript_ref: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

/// Input payload for creating a persisted dream proposal with optional review evidence.
#[derive(Debug, Clone, Copy)]
pub struct DreamProposalInput<'a> {
    pub owner_id: &'a str,
    pub scope: &'a str,
    pub run_id: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
    pub value: &'a str,
    pub reason: &'a str,
    pub evidence: &'a str,
    pub reviewed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DreamProposal {
    pub proposal_id: String,
    pub run_id: String,
    pub kind: String,
    pub label: String,
    pub value: String,
    pub reason: String,
    pub state: String,
    pub owner_id: String,
    pub scope: String,
    pub created_at: String,
    pub updated_at: String,
    /// A verbatim transcript line that supports this proposal, when the
    /// second-pass review is enabled.
    #[serde(default)]
    pub evidence: String,
    #[serde(default)]
    pub reviewed: bool,
    /// The block value that was written when the proposal was applied.
    #[serde(default)]
    pub applied_value: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DreamCounter {
    steps: u32,
}

impl DreamCounter {
    pub fn from_steps(steps: u32) -> Self {
        Self { steps }
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }

    pub fn record_step(&mut self) {
        self.steps = self.steps.saturating_add(1);
    }

    pub fn reset(&mut self) {
        self.steps = 0;
    }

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

/// Append a lesson to a memory block without duplicating an existing line.
pub fn merge_lesson(existing: &str, lesson: &str) -> String {
    let lesson = lesson.trim();
    if lesson.is_empty() {
        return existing.to_owned();
    }
    if existing.trim().is_empty() {
        return lesson.to_owned();
    }
    let duplicate = existing.lines().any(|line| {
        line.trim()
            .trim_start_matches("- ")
            .trim()
            .eq_ignore_ascii_case(lesson)
    });
    if duplicate {
        return existing.to_owned();
    }
    let mut merged = existing.trim_end().to_owned();
    merged.push('\n');
    merged.push_str("- ");
    merged.push_str(lesson);
    merged
}

#[derive(Clone)]
pub struct DreamStore {
    store: LettaStore,
}

impl DreamStore {
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &LettaStore {
        &self.store
    }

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
        self.propose_with_evidence(DreamProposalInput {
            owner_id,
            scope,
            run_id,
            kind,
            label,
            value,
            reason,
            evidence: "",
            reviewed: false,
        })
        .await
    }

    pub async fn propose_with_evidence(
        &self,
        draft: DreamProposalInput<'_>,
    ) -> LettaResult<DreamProposal> {
        let DreamProposalInput {
            owner_id,
            scope,
            run_id,
            kind,
            label,
            value,
            reason,
            evidence,
            reviewed,
        } = draft;
        let proposal_id = uuid::Uuid::new_v4().to_string();
        let now = crate::letta::time::now();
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
            created_at: now.clone(),
            updated_at: now,
            evidence: evidence.to_string(),
            reviewed,
            applied_value: None,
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
            "evidence": proposal.evidence,
            "reviewed": proposal.reviewed,
            "applied_value": proposal.applied_value,
        });
        self.store
            .engine()
            .upsert(DREAM_PROPOSAL_TABLE, &key, body)
            .await?;
        Ok(proposal)
    }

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

    /// Apply a proposal by writing its lesson into the target memory block.
    /// The block store records the previous value as a revision, so the write
    /// is reversible. Returns the resulting block value.
    pub async fn apply_proposal(
        &self,
        owner_id: &str,
        scope: &str,
        proposal_id: &str,
    ) -> LettaResult<String> {
        let key = crate::letta::blocks::block_key(owner_id, scope, proposal_id);
        let Some(row) = self
            .store
            .engine()
            .select_one(DREAM_PROPOSAL_TABLE, &key)
            .await?
        else {
            return Err(LettaError::not_found("dream proposal", proposal_id));
        };
        let proposal: DreamProposal = serde_json::from_value(row).map_err(|error| {
            LettaError::Storage(format!("cannot read the dream proposal: {error}"))
        })?;
        if proposal.state == ProposalState::Rejected.as_str() {
            return Err(LettaError::Invalid(format!(
                "proposal {proposal_id} was rejected and cannot be applied"
            )));
        }
        if proposal.state == ProposalState::Applied.as_str() {
            return proposal.applied_value.ok_or_else(|| {
                LettaError::Invalid(format!("proposal {proposal_id} is already applied"))
            });
        }
        let Some(block) = self
            .store
            .blocks()
            .get(owner_id, scope, &proposal.label)
            .await?
        else {
            return Err(LettaError::not_found(
                "memory block",
                proposal.label.clone(),
            ));
        };
        let merged = merge_lesson(&block.value, &proposal.value);
        let reason = format!(
            "dream proposal {proposal_id}: {}",
            if proposal.reason.is_empty() {
                "no reason given"
            } else {
                &proposal.reason
            }
        );
        let edit = self
            .store
            .blocks()
            .edit(
                owner_id,
                scope,
                &proposal.label,
                &merged,
                Actor::Operator,
                Some(&reason),
                Some(block.version),
            )
            .await?;
        self.store
            .engine()
            .upsert(
                DREAM_PROPOSAL_TABLE,
                &key,
                serde_json::json!({ "applied_value": edit.block.value }),
            )
            .await?;
        Ok(edit.block.value)
    }

    /// Replace the proposed lesson with a reviewed value.
    pub async fn revise(
        &self,
        owner_id: &str,
        scope: &str,
        proposal_id: &str,
        value: &str,
    ) -> LettaResult<()> {
        let value = value.trim();
        if value.is_empty() {
            return Err(LettaError::Invalid(
                "a revised value is required".to_string(),
            ));
        }
        let key = crate::letta::blocks::block_key(owner_id, scope, proposal_id);
        self.store
            .engine()
            .upsert(
                DREAM_PROPOSAL_TABLE,
                &key,
                serde_json::json!({
                    "value": value,
                    "state": ProposalState::Revised.as_str(),
                    "reviewed": true,
                    "updated_at": crate::letta::time::now(),
                }),
            )
            .await
    }

    pub async fn decide(
        &self,
        owner_id: &str,
        scope: &str,
        proposal_id: &str,
        state: ProposalState,
    ) -> LettaResult<()> {
        if state == ProposalState::Applied {
            self.apply_proposal(owner_id, scope, proposal_id).await?;
        }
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

    async fn write_counter(&self, owner_id: &str, scope: &str, steps: u32) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, "counter");
        self.store
            .engine()
            .upsert(
                DREAM_STATE_TABLE,
                &key,
                serde_json::json!({
                    "owner_id": owner_id,
                    "scope": scope,
                    "steps": steps as i64,
                }),
            )
            .await
    }

    pub async fn counter(&self, owner_id: &str, scope: &str) -> LettaResult<DreamCounter> {
        let key = crate::letta::blocks::block_key(owner_id, scope, "counter");
        let Some(row) = self
            .store
            .engine()
            .select_one(DREAM_STATE_TABLE, &key)
            .await?
        else {
            return Ok(DreamCounter::default());
        };
        let steps = row
            .get("steps")
            .and_then(|value| value.as_i64())
            .unwrap_or(0)
            .clamp(0, u32::MAX as i64) as u32;
        Ok(DreamCounter::from_steps(steps))
    }

    pub async fn record_step(&self, owner_id: &str, scope: &str) -> LettaResult<DreamCounter> {
        let mut counter = self.counter(owner_id, scope).await?;
        counter.record_step();
        self.write_counter(owner_id, scope, counter.steps()).await?;
        Ok(counter)
    }

    pub async fn reset_counter(&self, owner_id: &str, scope: &str) -> LettaResult<()> {
        self.write_counter(owner_id, scope, 0).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dream_is_not_due_while_it_is_off() {
        let settings = DreamSettings {
            enabled: false,
            ..Default::default()
        };
        let counter = DreamCounter { steps: 1_000 };
        assert!(!counter.is_due(&settings, false));
    }

    #[test]
    fn a_dream_is_due_after_the_step_interval() {
        let settings = DreamSettings {
            enabled: true,
            trigger: DreamTrigger::Steps,
            interval_steps: 3,
            ..Default::default()
        };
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
        let mut settings = DreamSettings {
            enabled: true,
            on_compaction: true,
            ..Default::default()
        };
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

    #[test]
    fn merging_a_lesson_appends_once() {
        let merged = merge_lesson("existing rule", "new rule");
        assert_eq!(merged, "existing rule\n- new rule");
        let merged_again = merge_lesson(&merged, "new rule");
        assert_eq!(merged_again, merged);
        let merged_case = merge_lesson(&merged, "NEW RULE");
        assert_eq!(merged_case, merged);
    }

    #[test]
    fn merging_an_empty_lesson_changes_nothing() {
        assert_eq!(merge_lesson("existing rule", "  "), "existing rule");
        assert_eq!(merge_lesson("", "new rule"), "new rule");
    }

    #[test]
    fn a_counter_round_trips_through_its_value() {
        let counter = DreamCounter::from_steps(7);
        assert_eq!(counter.steps(), 7);
    }

    #[test]
    fn auto_apply_is_on_unless_explicitly_disabled() {
        assert!(auto_apply_from_env(None));
        assert!(auto_apply_from_env(Some("1")));
        assert!(!auto_apply_from_env(Some("false")));
        assert!(!auto_apply_from_env(Some(" OFF ")));
        assert!(!auto_apply_from_env(Some("no")));
        assert!(!auto_apply_from_env(Some("0")));
    }
}
