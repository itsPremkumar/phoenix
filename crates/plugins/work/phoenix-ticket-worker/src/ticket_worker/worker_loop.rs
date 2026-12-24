use std::sync::Arc;

use async_trait::async_trait;
use phoenix_kanban::{CardPatch, CardStatus, KanbanCard, KanbanService};
use phoenix_proactive::{FeedbackDecision, ProactiveEngine, SignalKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketWorkerConfig {
    pub board_id: String,
    pub bot_name: String,
    pub poll_seconds: u64,
    pub claim_unassigned: bool,
    #[serde(default)]
    pub proactive_only: bool,
}

impl Default for TicketWorkerConfig {
    fn default() -> Self {
        Self {
            board_id: "default".to_string(),
            bot_name: "phoenix-worker".to_string(),
            poll_seconds: 5,
            claim_unassigned: true,
            proactive_only: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerOutcome {
    Ready,
    Blocked,
    Failed,
    Dropped,
}

/// Map a terminal worker outcome to the feedback it must record on the
/// proactive engine, so every finished ticket trains future judgments.
pub fn feedback_for_outcome(outcome: WorkerOutcome) -> Option<FeedbackDecision> {
    match outcome {
        WorkerOutcome::Ready => Some(FeedbackDecision::Accept),
        WorkerOutcome::Dropped => Some(FeedbackDecision::Ignore),
        WorkerOutcome::Blocked => Some(FeedbackDecision::Snooze),
        WorkerOutcome::Failed => Some(FeedbackDecision::Reject),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerReport {
    pub outcome: WorkerOutcome,
    pub summary: String,
    pub evidence: Option<String>,
    pub progress: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerTicket {
    pub card_id: String,
    pub board_id: String,
    pub title: String,
    pub description: Option<String>,
    pub evidence: Option<String>,
}

#[async_trait]
pub trait TicketExecutor: Send + Sync {
    async fn execute(&self, ticket: &WorkerTicket) -> WorkerReport;
}

pub struct TicketWorker {
    kanban: Arc<KanbanService>,
    config: TicketWorkerConfig,
    executor: Arc<dyn TicketExecutor>,
    proactive: Option<Arc<ProactiveEngine>>,
    report_verifier: Option<Arc<dyn super::TicketReportVerifier>>,
}

impl TicketWorker {
    pub fn new(
        kanban: Arc<KanbanService>,
        config: TicketWorkerConfig,
        executor: Arc<dyn TicketExecutor>,
        proactive: Option<Arc<ProactiveEngine>>,
    ) -> Self {
        Self {
            kanban,
            config,
            executor,
            proactive,
            report_verifier: None,
        }
    }

    pub fn with_report_verifier(mut self, verifier: Arc<dyn super::TicketReportVerifier>) -> Self {
        self.report_verifier = Some(verifier);
        self
    }

    pub async fn claim_next(&self) -> Result<Option<KanbanCard>, String> {
        let ready = self
            .kanban
            .list_cards(&self.config.board_id, Some("ready"), None)
            .await
            .map_err(|e| e.to_string())?;

        let candidate = ready
            .into_iter()
            .find(|card| match card.assignee.as_deref() {
                Some(assignee) => assignee == self.config.bot_name,
                None => {
                    self.config.claim_unassigned
                        && (!self.config.proactive_only
                            || card
                                .evidence
                                .as_deref()
                                .is_some_and(|ev| ev.contains("proactive_card_id")))
                }
            });

        let Some(card) = candidate else {
            return Ok(None);
        };

        let claimed = self
            .kanban
            .move_card(
                &self.config.board_id,
                &card.id,
                CardStatus::InProgress,
                Some(format!("claimed by {}", self.config.bot_name)),
                &self.config.bot_name,
            )
            .await
            .map_err(|e| e.to_string())?;

        if !Self::claim_is_ours(&claimed, &self.config.bot_name) {
            // Another worker may have moved the same card between the list and
            // the move. Confirm ownership with a real write and re-read; a lost
            // race must not execute a second agent turn for the same card.
            let updated = self
                .kanban
                .update_card(
                    &self.config.board_id,
                    &claimed.id,
                    CardPatch {
                        assignee: Some(Some(self.config.bot_name.clone())),
                        ..Default::default()
                    },
                    &self.config.bot_name,
                )
                .await
                .map_err(|error| error.to_string())?;
            if !Self::claim_is_ours(&updated, &self.config.bot_name) {
                return Ok(None);
            }
            return Ok(Some(updated));
        }

        Ok(Some(claimed))
    }

    fn claim_is_ours(card: &KanbanCard, bot: &str) -> bool {
        card.assignee.as_deref() == Some(bot)
    }

    pub async fn work_next(&self) -> Result<bool, String> {
        let Some(card) = self.claim_next().await? else {
            return Ok(false);
        };

        let ticket = WorkerTicket {
            card_id: card.id.clone(),
            board_id: self.config.board_id.clone(),
            title: card.title.clone(),
            description: card.description.clone(),
            evidence: card.evidence.clone(),
        };

        if let Some(verifier) = &self.report_verifier {
            if let Some(refusal) =
                super::report_verification::preflight_ticket(verifier.as_ref(), &ticket).await
            {
                self.apply_report(&card, refusal).await?;
                return Ok(true);
            }
        }

        let report = self.executor.execute(&ticket).await;
        self.apply_report(&card, report).await?;
        Ok(true)
    }

    pub(crate) async fn apply_report(
        &self,
        card: &KanbanCard,
        report: WorkerReport,
    ) -> Result<(), String> {
        let report = if let Some(verifier) = &self.report_verifier {
            let ticket = WorkerTicket {
                card_id: card.id.clone(),
                board_id: self.config.board_id.clone(),
                title: card.title.clone(),
                description: card.description.clone(),
                evidence: card.evidence.clone(),
            };
            let report =
                super::report_verification::verify_report(verifier.as_ref(), &ticket, report).await;
            if report.outcome == WorkerOutcome::Ready {
                self.kanban
                    .update_card(
                        &self.config.board_id,
                        &card.id,
                        CardPatch {
                            evidence: report.evidence.clone(),
                            progress: Some(report.progress),
                            ..Default::default()
                        },
                        &self.config.bot_name,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
            }
            if report.outcome == WorkerOutcome::Blocked || report.outcome == WorkerOutcome::Failed {
                self.kanban
                    .update_card(
                        &self.config.board_id,
                        &card.id,
                        CardPatch {
                            progress: Some(None),
                            ..Default::default()
                        },
                        &self.config.bot_name,
                    )
                    .await
                    .map_err(|error| error.to_string())?;
            }
            report
        } else {
            report
        };
        let kind = Self::extract_signal_kind(card);
        let decision = feedback_for_outcome(report.outcome);

        match report.outcome {
            WorkerOutcome::Ready => {
                self.kanban
                    .move_card(
                        &self.config.board_id,
                        &card.id,
                        CardStatus::Review,
                        Some(report.summary.clone()),
                        &self.config.bot_name,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                if self.report_verifier.is_none() {
                    self.kanban
                        .update_card(
                            &self.config.board_id,
                            &card.id,
                            CardPatch {
                                evidence: report.evidence.or_else(|| card.evidence.clone()),
                                progress: Some(
                                    report
                                        .progress
                                        .or_else(|| self.report_verifier.is_none().then_some(1.0)),
                                ),
                                ..Default::default()
                            },
                            &self.config.bot_name,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
            WorkerOutcome::Dropped => {
                self.kanban
                    .move_card(
                        &self.config.board_id,
                        &card.id,
                        CardStatus::Done,
                        Some(format!("dropped: {}", report.summary)),
                        &self.config.bot_name,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
            }
            WorkerOutcome::Blocked => {
                self.kanban
                    .move_card(
                        &self.config.board_id,
                        &card.id,
                        CardStatus::Blocked,
                        Some(report.summary),
                        &self.config.bot_name,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
            }
            WorkerOutcome::Failed => {
                self.kanban
                    .move_card(
                        &self.config.board_id,
                        &card.id,
                        CardStatus::Blocked,
                        Some(format!("failed: {}", report.summary)),
                        &self.config.bot_name,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        if let (Some(proactive), Some(decision)) = (&self.proactive, decision) {
            proactive.record_feedback(kind, decision, &card.title).await;
        }
        Ok(())
    }

    fn extract_signal_kind(card: &KanbanCard) -> SignalKind {
        if let Some(evidence) = card.evidence.as_deref() {
            if let Ok(parsed) = serde_json::from_str::<Value>(evidence) {
                if let Some(kind_str) = parsed.get("signal_kind").and_then(Value::as_str) {
                    if let Some(kind) = SignalKind::parse(kind_str) {
                        return kind;
                    }
                }
            }
        }
        if let Some(desc) = card.description.as_deref() {
            for token in desc.split_whitespace() {
                if let Some(kind_str) = token.strip_prefix("kind=") {
                    if let Some(kind) = SignalKind::parse(kind_str) {
                        return kind;
                    }
                }
            }
        }
        SignalKind::Custom
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_is_only_ours_when_the_store_names_our_bot() {
        let mut card = KanbanCard::new("card-1", "task", CardStatus::InProgress);
        assert!(!TicketWorker::claim_is_ours(&card, "phoenix-worker"));
        card.assignee = Some("phoenix-worker".into());
        assert!(TicketWorker::claim_is_ours(&card, "phoenix-worker"));
        assert!(!TicketWorker::claim_is_ours(&card, "other-worker"));
    }
}
