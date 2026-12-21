//! The local review gate: destructive actions wait for a physical confirm.
//!
//! Only a [`HudEvent::Confirm`](phoenix_desktop_types::HudEvent::Confirm)
//! carrying the pending review id executes a parked action, and only once.
//! Model or MCP callers reach the session through [`crate::ControlHandle`],
//! whose commands can never clear
//! [`SessionState::Reviewing`](phoenix_desktop_types::SessionState::Reviewing).

use phoenix_desktop_types::{Action, Observation, ReviewPrompt, SessionState};
use phoenix_storage_facade::desktop::{APPROVAL_APPROVED, APPROVAL_CANCELLED};
use tokio::time::Instant;

use crate::owner::{
    action_label, point_target, same_monitors, window_title, ActionEnd, ElementBinding, Session,
};
use crate::records::{
    ACTION_OUTCOME_CANCELLED, ACTION_OUTCOME_CONFIRMED, ACTION_OUTCOME_INTERRUPTED,
    ACTION_OUTCOME_REFUSED, LOCAL_PRINCIPAL, SYSTEM_PRINCIPAL,
};

/// A destructive action parked until the HUD confirms or cancels it.
pub(crate) struct Pending {
    /// Id the confirm or cancel event must carry.
    pub(crate) review_id: u64,
    /// Action executed on confirmation.
    pub(crate) action: Action,
    /// Observation the action was planned against.
    pub(crate) baseline: Observation,
    /// When the action was submitted, for the recorded latency.
    pub(crate) started: Instant,
    /// Resolved element target, when the action addresses one.
    pub(crate) binding: Option<ElementBinding>,
}

impl Session {
    /// Park `action` for local review and present the prompt on the HUD.
    ///
    /// Held keys and buttons are released before the session enters
    /// [`SessionState::Reviewing`]: the parked action may wait for a human, and
    /// nothing may stay pressed meanwhile. When the HUD cannot present the
    /// prompt the action is refused and the session returns to `Active`: a
    /// review that cannot be confirmed must never execute.
    pub(crate) async fn propose(
        &mut self,
        action: Action,
        baseline: Observation,
        started: Instant,
        binding: Option<ElementBinding>,
    ) {
        self.release_held();
        let review_id = match self.shared.enter_review() {
            Ok(review_id) => review_id,
            Err(error) => {
                self.refuse(&error.to_string());
                self.record_action(baseline.id, &action, ACTION_OUTCOME_REFUSED, started)
                    .await;
                return;
            }
        };
        let prompt = ReviewPrompt {
            review_id,
            summary: action_label(&action),
            deadline_ms: None,
        };
        let target = point_target(&action);
        let presented = self.present(
            baseline.bounds,
            "Reviewing: confirm on the desktop HUD",
            Some(prompt),
            target,
        );
        match presented {
            Ok(()) => {
                self.records.status(SessionState::Reviewing).await;
                self.records.approval_requested(review_id, &action).await;
                self.pending = Some(Pending {
                    review_id,
                    action,
                    baseline,
                    started,
                    binding,
                });
            }
            Err(error) => {
                if let Err(back) = self.shared.transition(SessionState::Active) {
                    tracing::error!(%back, "failed to leave review after a HUD failure");
                }
                self.refuse(&format!("the HUD could not present the review: {error}"));
                self.record_action(baseline.id, &action, ACTION_OUTCOME_REFUSED, started)
                    .await;
            }
        }
    }

    /// Execute the pending action when the HUD confirms its id.
    ///
    /// The screen may have changed while the review waited, so the action is
    /// revalidated against a fresh capture (display bounds, monitor set and
    /// focused window) and re-gated by the safety policy before it runs. A
    /// failed revalidation or a policy refusal withdraws the action, records
    /// the approval as cancelled and returns to `Active`; the approval is only
    /// recorded as approved once both checks passed.
    ///
    /// A confirm with any other id is ignored; the pending action is taken
    /// before revalidation, so exactly one confirm can run it.
    pub(crate) async fn confirm(&mut self, review_id: u64) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if pending.review_id != review_id {
            self.pending = Some(pending);
            return;
        }
        if let Err(error) = self.shared.transition(SessionState::Active) {
            tracing::error!(%error, "failed to leave review on confirm");
            return;
        }
        self.records.status(SessionState::Active).await;
        if let Err(reason) = self.confirm_may_run(&pending).await {
            self.withdraw_approval(&pending).await;
            self.refuse_pending(&pending, &reason).await;
            return;
        }
        self.records
            .approval_decided(pending.review_id, APPROVAL_APPROVED, LOCAL_PRINCIPAL)
            .await;
        if let Err(error) = self.present(pending.baseline.bounds, "Active", None, None) {
            tracing::debug!(%error, "could not present the post-review status");
        }
        self.perform_confirmed(&pending).await;
    }

    /// Revalidate and re-gate a parked action before it executes.
    ///
    /// Returns the refusal reason when the screen changed or the policy
    /// refused the action; the caller then withdraws the approval.
    async fn confirm_may_run(&mut self, pending: &Pending) -> Result<(), String> {
        let fresh = self.revalidate(&pending.baseline).await?;
        let window = self
            .policy_window(&pending.action, pending.binding.as_ref(), &fresh)
            .map_err(|error| error.to_string())?;
        let label = action_label(&pending.action);
        // The local review already happened, so a still-positive gate proceeds
        // and only a policy refusal stops the action.
        self.policy
            .gate(&label, window.as_deref())
            .map(|_needs_review| ())
            .map_err(|error| error.to_string())
    }

    /// Record the parked approval as cancelled after a confirm could not
    /// proceed.
    ///
    /// The system withdraws it: the human did confirm, but revalidation or
    /// policy refused the action, and no approval row may stay pending.
    async fn withdraw_approval(&self, pending: &Pending) {
        self.records
            .approval_decided(pending.review_id, APPROVAL_CANCELLED, SYSTEM_PRINCIPAL)
            .await;
    }

    /// Perform a confirmed action and record its outcome.
    async fn perform_confirmed(&mut self, pending: &Pending) {
        let end = self
            .perform(
                pending.action.clone(),
                pending.baseline.bounds,
                pending.binding.as_ref(),
            )
            .await;
        let outcome = match end {
            ActionEnd::Executed => ACTION_OUTCOME_CONFIRMED,
            ActionEnd::Refused => ACTION_OUTCOME_REFUSED,
            ActionEnd::Interrupted => ACTION_OUTCOME_INTERRUPTED,
        };
        self.record_action(
            pending.baseline.id,
            &pending.action,
            outcome,
            pending.started,
        )
        .await;
    }

    /// Capture again and require the display state to match `baseline`.
    ///
    /// Returns the fresh observation, or the refusal reason when the capture
    /// failed or the screen changed while the review waited.
    async fn revalidate(&mut self, baseline: &Observation) -> Result<Observation, String> {
        let fresh = self
            .capture()
            .await
            .map_err(|error| format!("capture failed before the confirmed action: {error}"))?;
        self.shared.set_latest(fresh.clone());
        if fresh.bounds != baseline.bounds
            || !same_monitors(&fresh.monitors, &baseline.monitors)
            || window_title(&fresh) != window_title(baseline)
        {
            return Err("the screen changed while the action waited for review".into());
        }
        Ok(fresh)
    }

    /// Refuse a parked action and record the refusal.
    async fn refuse_pending(&self, pending: &Pending, reason: &str) {
        self.refuse(reason);
        self.record_action(
            pending.baseline.id,
            &pending.action,
            ACTION_OUTCOME_REFUSED,
            pending.started,
        )
        .await;
    }

    /// Drop the pending action when the HUD cancels its id.
    ///
    /// A cancel with any other id is ignored.
    pub(crate) async fn cancel(&mut self, review_id: u64) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if pending.review_id != review_id {
            self.pending = Some(pending);
            return;
        }
        let bounds = pending.baseline.bounds;
        if let Err(error) = self.shared.transition(SessionState::Active) {
            tracing::error!(%error, "failed to leave review on cancel");
            return;
        }
        self.records.status(SessionState::Active).await;
        self.records
            .approval_decided(pending.review_id, APPROVAL_CANCELLED, LOCAL_PRINCIPAL)
            .await;
        self.record_action(
            pending.baseline.id,
            &pending.action,
            ACTION_OUTCOME_CANCELLED,
            pending.started,
        )
        .await;
        if let Err(error) = self.present(bounds, "Active", None, None) {
            tracing::debug!(%error, "could not present the post-review status");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phoenix_desktop_types::testing::{FakeDriver, FakeHud};
    use phoenix_desktop_types::{
        Action, ConfirmPolicy, ControlError, Envelope, HudEvent, MouseButton, ObservationId,
        Primitive, Rect, SafetyPolicy, SessionState, Target, WindowInfo,
    };
    use phoenix_storage_facade::desktop::APPROVAL_CANCELLED;

    use crate::owner::Owner;
    use crate::records::ACTION_OUTCOME_CANCELLED;
    use crate::support::{self, point, settle, RecordingRepository, ScriptedAccessibility};
    use crate::ControlHandle;

    fn envelope(observation_id: u64) -> Envelope {
        Envelope {
            observation_id: ObservationId(observation_id),
            revision: 0,
        }
    }

    fn review_id(handle: &ControlHandle) -> Result<u64, Box<dyn std::error::Error>> {
        match handle.status().review_id {
            Some(review_id) => Ok(review_id),
            None => Err("no review is pending".into()),
        }
    }

    /// Spawn a session and park one destructive action in `Reviewing`.
    async fn reviewing(
    ) -> Result<(Arc<FakeDriver>, Arc<FakeHud>, ControlHandle), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud.clone(), SafetyPolicy::default());
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        Ok((driver, hud, handle))
    }

    #[tokio::test]
    async fn a_destructive_action_parks_in_reviewing_and_performs_nothing(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (driver, hud, handle) = reviewing().await?;
        assert_eq!(handle.status().state, SessionState::Reviewing);
        assert!(handle.status().review_id.is_some());
        assert_eq!(driver.performed(), Vec::new());
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.review.is_some()));
        Ok(())
    }

    #[tokio::test]
    async fn a_matching_confirm_performs_the_action_exactly_once(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (driver, hud, handle) = reviewing().await?;
        let review_id = review_id(&handle)?;
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;
        assert_eq!(
            driver.performed(),
            vec![Primitive::Text {
                text: "delete draft".into()
            }]
        );
        assert_eq!(handle.status().state, SessionState::Active);

        // A second confirm for the same id finds no pending review.
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;
        assert_eq!(driver.performed().len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn a_confirm_with_a_stale_id_is_ignored() -> Result<(), Box<dyn std::error::Error>> {
        let (driver, hud, handle) = reviewing().await?;
        let first = review_id(&handle)?;
        assert!(hud.send_event(HudEvent::Confirm(first)));
        settle().await;

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "delete another".into(),
            },
        )?;
        settle().await;
        let second = review_id(&handle)?;
        assert_ne!(first, second);

        assert!(hud.send_event(HudEvent::Confirm(first)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Reviewing);
        assert_eq!(
            driver.performed(),
            vec![Primitive::Text {
                text: "delete draft".into()
            }]
        );
        Ok(())
    }

    #[tokio::test]
    async fn commands_cannot_clear_reviewing() -> Result<(), Box<dyn std::error::Error>> {
        let (driver, _hud, handle) = reviewing().await?;

        let resume = handle.resume().await;
        assert!(matches!(
            resume,
            Err(ControlError::InvalidRequest(message)) if message.contains("Reviewing")
        ));
        let submit = handle.submit(
            envelope(u64::MAX),
            Action::Move {
                to: point(0.1, 0.1),
            },
        );
        assert!(matches!(
            submit,
            Err(ControlError::InvalidRequest(message)) if message.contains("Reviewing")
        ));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Reviewing);
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn a_matching_cancel_returns_to_active_without_performing(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (driver, hud, handle) = reviewing().await?;
        let review_id = review_id(&handle)?;
        assert!(hud.send_event(HudEvent::Cancel(review_id)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Active);
        assert_eq!(driver.performed(), Vec::new());
        Ok(())
    }

    #[tokio::test]
    async fn a_confirm_refuses_when_the_screen_changed_during_review(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (driver, hud, handle) = reviewing().await?;
        let review_id = review_id(&handle)?;
        driver.set_active_window(Some(WindowInfo {
            title: "Terminal".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: true,
        }));

        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;
        assert_eq!(handle.status().state, SessionState::Active);
        assert_eq!(driver.performed(), Vec::new());
        assert!(hud
            .presented()
            .iter()
            .any(|scene| scene.context.status_text.contains("changed")));
        Ok(())
    }

    #[tokio::test]
    async fn a_confirm_refused_by_revalidation_records_the_approval_cancelled(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("review-owner");
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver.clone(), hud.clone(), SafetyPolicy::default())
            .with_records(Arc::new(repository.clone()))
            .spawn();
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        let review_id = review_id(&handle)?;

        // The screen changes while the human is looking at the prompt.
        driver.set_active_window(Some(WindowInfo {
            title: "Terminal".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: true,
        }));
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;
        assert_eq!(driver.performed(), Vec::new());

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.approvals.len(), 1);
        let approval = rows
            .approvals
            .first()
            .ok_or("the approval row is missing")?;
        assert_eq!(
            approval.decision, APPROVAL_CANCELLED,
            "a confirm that revalidation refused must never be recorded as approved"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_confirm_refused_by_policy_records_the_approval_cancelled(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("review-owner");
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let accessibility = Arc::new(ScriptedAccessibility::new(vec![WindowInfo {
            title: "Editor".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: false,
        }]));
        let policy = SafetyPolicy {
            confirm: ConfirmPolicy::Always,
            allowed_windows: vec!["Editor".into()],
            ..SafetyPolicy::default()
        };
        let (handle, task) = Owner::new(driver.clone(), hud.clone(), policy)
            .with_accessibility(accessibility.clone())
            .with_records(Arc::new(repository.clone()))
            .spawn();
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Click {
                target: Target::Element(0),
                button: MouseButton::Left,
                count: 1,
            },
        )?;
        settle().await;
        assert_eq!(handle.status().state, SessionState::Reviewing);
        let review_id = review_id(&handle)?;

        // The element window leaves the allowlist while the review waits.
        accessibility.set_windows(vec![WindowInfo {
            title: "Terminal".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            focused: false,
        }]);
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;
        assert_eq!(driver.performed(), Vec::new());

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.approvals.len(), 1);
        let approval = rows
            .approvals
            .first()
            .ok_or("the approval row is missing")?;
        assert_eq!(approval.decision, APPROVAL_CANCELLED);
        Ok(())
    }

    #[tokio::test]
    async fn entering_review_releases_held_inputs() -> Result<(), Box<dyn std::error::Error>> {
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, _task) = support::spawn(driver.clone(), hud, SafetyPolicy::default());
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Key {
                chord: "ctrl".into(),
                down: true,
            },
        )?;
        settle().await;
        assert_eq!(
            driver.held_inputs(),
            vec![Primitive::Key {
                name: "ctrl".into(),
                pressed: true
            }]
        );

        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        assert_eq!(handle.status().state, SessionState::Reviewing);
        assert_eq!(
            driver.held_inputs(),
            Vec::new(),
            "the review prompt must not appear with an input still pressed"
        );
        assert_eq!(
            driver.performed().last(),
            Some(&Primitive::Key {
                name: "ctrl".into(),
                pressed: false
            })
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_takeover_while_reviewing_withdraws_the_pending_review(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = RecordingRepository::new("review-owner");
        let driver = Arc::new(FakeDriver::new());
        let hud = Arc::new(FakeHud::new());
        let (handle, task) = Owner::new(driver.clone(), hud.clone(), SafetyPolicy::default())
            .with_records(Arc::new(repository.clone()))
            .spawn();
        let observation = handle.capture().await?;
        handle.submit(
            envelope(observation.id.0),
            Action::Type {
                text: "delete draft".into(),
            },
        )?;
        settle().await;
        let review_id = review_id(&handle)?;

        handle.pause();
        settle().await;
        assert_eq!(handle.status().state, SessionState::Paused);
        assert_eq!(handle.status().review_id, None);

        // A later confirm for the withdrawn id finds nothing to run.
        assert!(hud.send_event(HudEvent::Confirm(review_id)));
        settle().await;
        assert_eq!(driver.performed(), Vec::new());
        assert_eq!(handle.status().state, SessionState::Paused);

        handle.stop().await?;
        task.await?;

        let rows = repository.rows();
        assert_eq!(rows.approvals.len(), 1);
        let approval = rows
            .approvals
            .first()
            .ok_or("the approval row is missing")?;
        assert_eq!(approval.decision, APPROVAL_CANCELLED);
        assert_eq!(rows.actions.len(), 1);
        let action = rows.actions.first().ok_or("the action row is missing")?;
        assert_eq!(action.outcome, ACTION_OUTCOME_CANCELLED);
        Ok(())
    }
}
