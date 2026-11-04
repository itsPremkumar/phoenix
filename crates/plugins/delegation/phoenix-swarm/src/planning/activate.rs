//! Validation-marking, activation, and rejection of proposed plans.

use crate::error::{Result, SwarmError};
use crate::types::*;

use super::proposals::PlanningService;

impl PlanningService {
    /// Mark a `Proposed` plan as `Validated` (idempotent if already `Validated`).
    /// Errors if the plan is in any other state.
    pub async fn mark_validated(&self, proposal_id: &str, now: &str) -> Result<()> {
        let mut p = self
            .store
            .get_proposal(proposal_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(format!("plan proposal `{proposal_id}`")))?;

        match p.status {
            ProposalStatus::Validated => return Ok(()),
            ProposalStatus::Proposed => {}
            other => {
                return Err(SwarmError::Invalid(format!(
                    "proposal `{proposal_id}` is {cur:?}; only Proposed plans can be validated",
                    cur = other
                )));
            }
        }

        p.status = ProposalStatus::Validated;
        p.validated_at = Some(now.to_string());
        let swarm_id = p.swarm_id.clone();

        self.store.put_proposal(&p).await?;

        let event = SwarmEvent::new(
            format!("evt-{proposal_id}-validated"),
            Some(swarm_id),
            None,
            None,
            SwarmEventKind::PlanValidated,
            serde_json::json!({ "plan_id": proposal_id }),
            now,
        );
        self.store.append_event(&event).await?;
        Ok(())
    }

    /// Activate a `Validated` plan.
    ///
    /// When `config.operator_activation_required` is set, any `activated_by` that does not
    /// start with `"operator:"` is rejected with [`SwarmError::ActivationRequired`].
    /// On success the plan is marked `Activated`, stamped, persisted, and a `PlanActivated`
    /// event is emitted. Idempotent if already `Activated`.
    pub async fn activate(&self, proposal_id: &str, activated_by: &str, now: &str) -> Result<()> {
        let mut p = self
            .store
            .get_proposal(proposal_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(format!("plan proposal `{proposal_id}`")))?;

        if p.status == ProposalStatus::Activated {
            return Ok(());
        }
        if p.status != ProposalStatus::Validated {
            return Err(SwarmError::Invalid(format!(
                "proposal `{proposal_id}` must be Validated before activation (current: {:?})",
                p.status
            )));
        }

        if self.config.operator_activation_required && !activated_by.starts_with("operator:") {
            return Err(SwarmError::ActivationRequired(proposal_id.to_string()));
        }

        p.status = ProposalStatus::Activated;
        p.activated_at = Some(now.to_string());
        p.activated_by = Some(activated_by.to_string());
        let swarm_id = p.swarm_id.clone();

        self.store.put_proposal(&p).await?;

        let event = SwarmEvent::new(
            format!("evt-{proposal_id}-activated"),
            Some(swarm_id),
            None,
            None,
            SwarmEventKind::PlanActivated,
            serde_json::json!({ "plan_id": proposal_id, "activated_by": activated_by }),
            now,
        );
        self.store.append_event(&event).await?;
        Ok(())
    }

    /// Reject a proposal with a human-readable reason.
    ///
    /// The plan is moved to `Rejected` and the reason is recorded. There is no dedicated
    /// event kind for rejection in the schema, so only persistence is performed.
    pub async fn reject(&self, proposal_id: &str, reason: &str, _now: &str) -> Result<()> {
        let mut p = self
            .store
            .get_proposal(proposal_id)
            .await?
            .ok_or_else(|| SwarmError::NotFound(format!("plan proposal `{proposal_id}`")))?;

        p.status = ProposalStatus::Rejected;
        p.reject_reason = Some(reason.to_string());

        self.store.put_proposal(&p).await?;
        Ok(())
    }
}
