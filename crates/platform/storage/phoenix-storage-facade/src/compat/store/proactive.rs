// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;

impl Store {
    pub async fn proactive_upsert_item(
        &self,
        _item: &crate::proactive::ProactiveItem,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_upsert_item")
    }

    pub async fn proactive_get_item(
        &self,
        _id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive::ProactiveItem>> {
        unavailable("proactive_get_item")
    }

    pub async fn proactive_list_items(
        &self,
        _status: Option<&str>,
        _owner_id: Option<&str>,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive::ProactiveItem>> {
        unavailable("proactive_list_items")
    }

    pub async fn proactive_decide_item(
        &self,
        _id: &str,
        _decision: &str,
        _decided_by: &str,
        _note: Option<&str>,
        _snooze_until: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::proactive::ProactiveItem>> {
        unavailable("proactive_decide_item")
    }

    pub async fn proactive_wake_snoozed(&self, _now: &str) -> phoenix_core::Result<u64> {
        unavailable("proactive_wake_snoozed")
    }

    pub async fn proactive_expire_items(&self, _now: &str) -> phoenix_core::Result<u64> {
        unavailable("proactive_expire_items")
    }

    pub async fn proactive_insert_feedback(
        &self,
        _id: &str,
        _item_id: &str,
        _owner_id: Option<&str>,
        _decision: &str,
        _note: Option<&str>,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_insert_feedback")
    }

    pub async fn proactive_feedback_stats(
        &self,
    ) -> phoenix_core::Result<Vec<crate::proactive::KindDecisionCounts>> {
        unavailable("proactive_feedback_stats")
    }

    pub async fn proactive_upsert_watch(
        &self,
        _rule: &crate::proactive::WatchRule,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_upsert_watch")
    }

    pub async fn proactive_list_watches(
        &self,
        _owner_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::proactive::WatchRule>> {
        unavailable("proactive_list_watches")
    }

    pub async fn proactive_delete_watch(&self, _id: &str) -> phoenix_core::Result<bool> {
        unavailable("proactive_delete_watch")
    }

    pub async fn proactive_set_watch_enabled(
        &self,
        _id: &str,
        _enabled: bool,
    ) -> phoenix_core::Result<Option<crate::proactive::WatchRule>> {
        unavailable("proactive_set_watch_enabled")
    }

    pub async fn proactive_mark_watch_triggered(
        &self,
        _id: &str,
        _at: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_mark_watch_triggered")
    }

    pub async fn proactive_ensure_system_watches(&self) -> phoenix_core::Result<usize> {
        unavailable("proactive_ensure_system_watches")
    }

    pub async fn proactive_get_state(
        &self,
        _key: &str,
    ) -> phoenix_core::Result<Option<serde_json::Value>> {
        unavailable("proactive_get_state")
    }

    pub async fn proactive_set_state(
        &self,
        _key: &str,
        _value: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_set_state")
    }

    pub async fn proactive_count_items_since(&self, _cutoff: &str) -> phoenix_core::Result<u64> {
        unavailable("proactive_count_items_since")
    }

    pub async fn proactive_pending_signatures(&self) -> phoenix_core::Result<Vec<String>> {
        unavailable("proactive_pending_signatures")
    }

    pub async fn proactive_recent_signatures(
        &self,
        _window_minutes: u32,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        unavailable("proactive_recent_signatures")
    }

    pub async fn proactive_last_item_created_at(&self) -> phoenix_core::Result<Option<String>> {
        unavailable("proactive_last_item_created_at")
    }

    pub async fn proactive_count_runs_state_since(
        &self,
        _state: &str,
        _modifier: &str,
    ) -> phoenix_core::Result<u64> {
        unavailable("proactive_count_runs_state_since")
    }

    pub async fn proactive_runs_finished_since(
        &self,
        _cutoff: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive::RunOutcome>> {
        unavailable("proactive_runs_finished_since")
    }

    pub async fn proactive_approvals_waiting_since(
        &self,
        _cutoff: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive::WaitingApproval>> {
        unavailable("proactive_approvals_waiting_since")
    }

    pub async fn proactive_pending_approval_count(&self) -> phoenix_core::Result<u64> {
        unavailable("proactive_pending_approval_count")
    }
}

#[async_trait::async_trait]
impl crate::ProactiveCandidateRepository for Store {
    async fn upsert(
        &self,
        input: &crate::proactive_candidates::ProactiveCandidateInput,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveCandidateUpsert> {
        self.repositories.proactive_candidates.upsert(input).await
    }
    async fn list(
        &self,
        owner_id: &str,
        status: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .list(owner_id, status, project_id, limit)
            .await
    }
    async fn get(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .get(owner_id, id)
            .await
    }
    async fn list_undispatched(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .list_undispatched(owner_id, limit)
            .await
    }
    async fn decide(
        &self,
        owner_id: &str,
        id: &str,
        decision: crate::proactive_candidates::ProactiveCandidateDecision,
        reason: Option<&str>,
        snoozed_until: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .decide(owner_id, id, decision, reason, snoozed_until)
            .await
    }
    async fn expire_candidate(
        &self,
        owner_id: &str,
        dedup_key: &str,
        reason: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .proactive_candidates
            .expire_candidate(owner_id, dedup_key, reason)
            .await
    }
    async fn record_dispatch(
        &self,
        owner_id: &str,
        candidate_id: &str,
        board_card_id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveCandidateEvent>>
    {
        self.repositories
            .proactive_candidates
            .record_dispatch(owner_id, candidate_id, board_card_id)
            .await
    }
    async fn reserve_goal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<
        Option<(
            crate::proactive_candidates::ProactiveCandidate,
            String,
            bool,
        )>,
    > {
        self.repositories
            .proactive_candidates
            .reserve_goal(owner_id, id)
            .await
    }
    async fn events(
        &self,
        owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveCandidateEvent>> {
        self.repositories
            .proactive_candidates
            .events(owner_id, candidate_id, limit)
            .await
    }
    async fn enqueue_signal(
        &self,
        input: &crate::proactive_candidates::ProactiveCandidateInput,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveSignalReceipt> {
        self.repositories
            .proactive_candidates
            .enqueue_signal(input)
            .await
    }
    async fn list_signals(
        &self,
        owner_id: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveSignalReceipt>> {
        self.repositories
            .proactive_candidates
            .list_signals(owner_id, status, limit)
            .await
    }
    async fn get_signal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveSignalReceipt>> {
        self.repositories
            .proactive_candidates
            .get_signal(owner_id, id)
            .await
    }
    async fn retry_signal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveSignalReceipt>> {
        self.repositories
            .proactive_candidates
            .retry_signal(owner_id, id)
            .await
    }
    async fn signal_events(
        &self,
        owner_id: &str,
        id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveSignalEvent>> {
        self.repositories
            .proactive_candidates
            .signal_events(owner_id, id, limit)
            .await
    }
    async fn reconcile_candidates(
        &self,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveReconciliationReport> {
        self.repositories
            .proactive_candidates
            .reconcile_candidates()
            .await
    }
    async fn notification_preferences(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveNotificationPreferences> {
        self.repositories
            .proactive_candidates
            .notification_preferences(owner_id)
            .await
    }
    async fn set_notification_preferences(
        &self,
        preferences: &crate::proactive_candidates::ProactiveNotificationPreferences,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveNotificationPreferences> {
        self.repositories
            .proactive_candidates
            .set_notification_preferences(preferences)
            .await
    }
    async fn enqueue_candidate_notifications(&self, limit: usize) -> phoenix_core::Result<usize> {
        self.repositories
            .proactive_candidates
            .enqueue_candidate_notifications(limit)
            .await
    }
    async fn list_notification_receipts(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveNotificationReceipt>> {
        self.repositories
            .proactive_candidates
            .list_notification_receipts(owner_id, limit)
            .await
    }
    async fn claim_notification(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveNotificationReceipt>>
    {
        self.repositories
            .proactive_candidates
            .claim_notification(owner_id)
            .await
    }
    async fn complete_notification(
        &self,
        owner_id: &str,
        id: &str,
        delivered: bool,
        error: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveNotificationReceipt>>
    {
        self.repositories
            .proactive_candidates
            .complete_notification(owner_id, id, delivered, error)
            .await
    }
    async fn approve_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactivePlanApproval> {
        self.repositories
            .proactive_candidates
            .approve_plan(owner_id, candidate_id, goal_id, plan_digest)
            .await
    }
    async fn current_plan_digest(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .proactive_candidates
            .current_plan_digest(owner_id, candidate_id, goal_id)
            .await
    }
    async fn activate_approved_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactivePlanApproval> {
        self.repositories
            .proactive_candidates
            .activate_approved_plan(owner_id, candidate_id, goal_id, plan_digest)
            .await
    }
    async fn goal_events(
        &self,
        _owner_id: &str,
        _goal_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveGoalEvent>> {
        self.repositories
            .proactive_candidates
            .goal_events(_owner_id, _goal_id, _limit)
            .await
    }
    async fn metrics(
        &self,
        _owner_id: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveMetrics> {
        self.repositories
            .proactive_candidates
            .metrics(_owner_id)
            .await
    }
    async fn record_outcome(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _input: &crate::proactive_candidates::ProactiveOutcomeInput,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveOutcome>> {
        self.repositories
            .proactive_candidates
            .record_outcome(_owner_id, _candidate_id, _input)
            .await
    }
    async fn outcomes(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveOutcome>> {
        self.repositories
            .proactive_candidates
            .outcomes(_owner_id, _candidate_id, _limit)
            .await
    }
    async fn process_pending_signals(&self, limit: usize) -> phoenix_core::Result<usize> {
        self.repositories
            .proactive_candidates
            .process_pending_signals(limit)
            .await
    }
}
