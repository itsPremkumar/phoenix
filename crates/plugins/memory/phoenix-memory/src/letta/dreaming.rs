use serde::{Deserialize, Serialize};

use crate::letta::error::LettaResult;
use crate::letta::schema::{DREAM_PROPOSAL_TABLE, DREAM_RUN_TABLE};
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DreamCounter {
    steps: u32,
}

impl DreamCounter {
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
