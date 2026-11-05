//! Proposal, decomposition, listing, and retrieval of swarm plans.

use std::sync::Arc;

use crate::config::SwarmConfig;
use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

use super::validate::validate_proposal;

/// Service owning the proposal lifecycle. Holds shared handles to the store and config.
#[derive(Clone)]
pub struct PlanningService {
    pub store: Arc<dyn SwarmStore>,
    pub config: Arc<SwarmConfig>,
}

impl PlanningService {
    /// Build a new planning service from shared store and config handles.
    pub fn new(store: Arc<dyn SwarmStore>, config: Arc<SwarmConfig>) -> Self {
        PlanningService { store, config }
    }

    /// Propose a bounded task decomposition.
    ///
    /// The proposal is first validated. On failure the underlying error is mapped to
    /// [`SwarmError::PlanInvalid`]. On success the plan is marked `Proposed`, stamped
    /// with `now`, persisted, and a `PlanProposed` event is emitted.
    pub async fn propose(&self, mut proposal: PlanProposal, now: &str) -> Result<PlanId> {
        if let Err((id, reason)) = validate_proposal(&proposal, &self.config) {
            return Err(SwarmError::PlanInvalid(id, reason));
        }

        proposal.status = ProposalStatus::Proposed;
        proposal.created_at = now.to_string();
        let id = proposal.id.clone();
        let swarm_id = proposal.swarm_id.clone();

        self.store.put_proposal(&proposal).await?;

        let event = SwarmEvent::new(
            format!("evt-{id}-proposed"),
            Some(swarm_id),
            None,
            None,
            SwarmEventKind::PlanProposed,
            serde_json::json!({ "plan_id": id }),
            now,
        );
        self.store.append_event(&event).await?;

        Ok(id)
    }

    /// A planning AID: deterministically *propose* (do not activate) a bounded decomposition
    /// of `parent_task_id` into `subtask_count` subtasks linked by a single `DependsOn`
    /// chain. No real LLM call is made; the result is a `Draft` plan.
    pub fn decompose(
        &self,
        swarm_id: &str,
        owner_id: &str,
        parent_task_id: &str,
        description: &str,
        subtask_count: u32,
    ) -> PlanProposal {
        let n = subtask_count.max(1);
        let mut tasks = Vec::with_capacity(n as usize);
        let mut edges = Vec::with_capacity((n.saturating_sub(1)) as usize);

        for i in 1..=n {
            let tid = format!("{parent_task_id}-s{i}");
            let title = format!("Subtask {i}/{n}: {description}");
            let priority = ((i - 1) % 10) + 1;

            tasks.push(PlanTask {
                id: tid.clone(),
                title: title.clone(),
                description: title,
                estimated_tokens: 10_000,
                required_role: None,
                priority,
            });

            if i > 1 {
                let prev = format!("{parent_task_id}-s{}", i - 1);
                edges.push(PlanEdge {
                    from: tid,
                    to: prev,
                    kind: EdgeKind::DependsOn,
                });
            }
        }

        let id = format!("plan:{swarm_id}:{parent_task_id}");
        let swarm = swarm_id.to_string();
        let owner = owner_id.to_string();

        PlanProposal {
            id,
            swarm_id: swarm,
            owner_id: owner,
            parent_plan_id: None,
            tasks,
            edges,
            requested_roles: Vec::new(),
            budget: Budget {
                max_tokens: 10_000u64.saturating_mul(n as u64),
                max_cost_usd: None,
                max_wall_secs: None,
            },
            acceptance: AcceptanceCriteria {
                definition_of_done: format!(
                    "All subtasks for `{description}` completed and verified."
                ),
                required_evidence: Vec::new(),
                min_confidence: 0.6,
            },
            status: ProposalStatus::Draft,
            created_at: String::new(),
            validated_at: None,
            activated_at: None,
            activated_by: None,
            reject_reason: None,
        }
    }

    /// List all proposals for a swarm.
    pub async fn list(&self, swarm_id: &str) -> Result<Vec<PlanProposal>> {
        self.store.proposals_for_swarm(swarm_id).await
    }

    /// Fetch a single proposal by id, or [`SwarmError::NotFound`].
    pub async fn get(&self, id: &str) -> Result<PlanProposal> {
        self.store
            .get_proposal(id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(format!("plan proposal `{id}`")))
    }
}
