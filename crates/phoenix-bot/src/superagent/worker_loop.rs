//! Autonomous Ticket Worker Loop: claims Ready Kanban tickets, executes them
//! via [`TicketExecutor`], moves cards to Review/Done/Blocked, and feeds
//! decisions back into [`phoenix_proactive::ProactiveEngine`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use phoenix_kanban::{CardPatch, CardStatus, KanbanCard, KanbanService};
use phoenix_proactive::{FeedbackDecision, ProactiveEngine, SignalKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Configuration for a bot's autonomous ticket polling worker.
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

/// Terminal or intermediate outcome reported by a [`TicketExecutor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerOutcome {
    Ready,
    Blocked,
    Failed,
    Dropped,
}

/// Result of executing one [`WorkerTicket`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerReport {
    pub outcome: WorkerOutcome,
    pub summary: String,
    pub evidence: Option<String>,
    pub progress: Option<f64>,
}

/// Normalized view of a claimed [`KanbanCard`] handed to a [`TicketExecutor`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerTicket {
    pub card_id: String,
    pub board_id: String,
    pub title: String,
    pub description: Option<String>,
    pub evidence: Option<String>,
}

/// Execution backend that turns a claimed [`WorkerTicket`] into a [`WorkerReport`].
#[async_trait]
pub trait TicketExecutor: Send + Sync {
    async fn execute(&self, ticket: &WorkerTicket) -> WorkerReport;
}

/// Autonomous worker that claims `Ready` Kanban cards, runs [`TicketExecutor`],
/// updates the Kanban board, and closes the feedback loop with [`ProactiveEngine`].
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

    /// Production workers must select a trusted evidence provider. Absence of
    /// actual acceptance evidence is a blocked result, never successful feedback.
    pub fn with_report_verifier(mut self, verifier: Arc<dyn super::TicketReportVerifier>) -> Self {
        self.report_verifier = Some(verifier);
        self
    }

    /// Claim the next eligible `Ready` card on the configured board.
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

        if claimed.assignee.is_none() {
            let _ = self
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
                .await;
        }

        Ok(Some(claimed))
    }

    /// Claim and execute a single ticket if one is available. Returns `Ok(true)`
    /// when a ticket was worked, `Ok(false)` when no claimable ticket existed.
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

    /// Apply a [`WorkerReport`] to the card and record proactive feedback.
    pub async fn apply_report(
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
                // Commit the actual proof before advertising Review. A failed
                // evidence write must not leave a successful-looking card.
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
                if let Some(proactive) = &self.proactive {
                    proactive
                        .record_feedback(kind, FeedbackDecision::Accept, &card.title)
                        .await;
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
                if let Some(proactive) = &self.proactive {
                    proactive
                        .record_feedback(kind, FeedbackDecision::Ignore, &card.title)
                        .await;
                }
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
        Ok(())
    }

    /// Poll and work tickets continuously until `stopped` is set to `true`.
    pub async fn run_until_stopped(&self, stopped: Arc<AtomicBool>) {
        let poll = Duration::from_secs(self.config.poll_seconds.max(1));
        while !stopped.load(Ordering::SeqCst) {
            if let Err(error) = self.work_next().await {
                tracing::warn!(
                    bot = %self.config.bot_name,
                    board = %self.config.board_id,
                    %error,
                    "ticket worker iteration failed"
                );
            }
            if stopped.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(poll).await;
        }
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
