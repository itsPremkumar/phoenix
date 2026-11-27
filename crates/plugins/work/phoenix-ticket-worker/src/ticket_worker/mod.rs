pub mod kanban_dispatch;
pub mod report_verification;
pub mod worker_loop;

pub use kanban_dispatch::KanbanCardDispatcher;
pub use report_verification::{
    DurableReceiptTicketReportVerifier, DurableRunReceipt, DurableRunReceiptStore,
    TicketReportVerifier, VerifiedTicketReport,
};
pub use report_verification::{prompt_digest, ticket_execution_prompt};
pub use worker_loop::{
    TicketExecutor, TicketWorker, TicketWorkerConfig, WorkerOutcome, WorkerReport, WorkerTicket,
};

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use chrono::Utc;
    use phoenix_core::Result as PhoenixResult;
    use phoenix_kanban::{
        BoardEvent, CardPriority, CardStatus, KanbanBoard, KanbanCard, KanbanRepository,
        KanbanService,
    };
    use phoenix_proactive::{
        AutonomyLevel, CardDispatcher, DispatchContext, EvidenceItem, ProactiveConfig,
        ProactiveEngine, SensitivityModel, SignalKind, SuggestionCard, SuggestionInbox,
        SuggestionStatus,
    };
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::sync::RwLock;

    #[derive(Default)]
    struct InMemoryKanbanRepo {
        cards: Mutex<HashMap<(String, String), KanbanCard>>,
        events: Mutex<Vec<BoardEvent>>,
        refuse_verified_evidence: std::sync::atomic::AtomicBool,
    }

    #[async_trait]
    impl KanbanRepository for InMemoryKanbanRepo {
        async fn get_board(&self, board_id: &str) -> PhoenixResult<KanbanBoard> {
            let mut board = KanbanBoard::new(board_id, format!("Board {board_id}"));
            let map = self.cards.lock().unwrap();
            board.cards = map
                .iter()
                .filter(|((b, _), _)| b == board_id)
                .map(|(_, card)| card.clone())
                .collect();
            Ok(board)
        }

        async fn list_cards(
            &self,
            board_id: &str,
            status: Option<&str>,
            assignee: Option<&str>,
        ) -> PhoenixResult<Vec<KanbanCard>> {
            let map = self.cards.lock().unwrap();
            let mut out: Vec<KanbanCard> = map
                .iter()
                .filter(|((b, _), card)| {
                    if b != board_id {
                        return false;
                    }
                    if let Some(st) = status {
                        if card.status.as_str() != st {
                            return false;
                        }
                    }
                    if let Some(asgn) = assignee {
                        if card.assignee.as_deref() != Some(asgn) {
                            return false;
                        }
                    }
                    true
                })
                .map(|(_, card)| card.clone())
                .collect();
            out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
            Ok(out)
        }

        async fn get_card(&self, card_id: &str) -> PhoenixResult<Option<KanbanCard>> {
            let map = self.cards.lock().unwrap();
            Ok(map
                .iter()
                .find(|((_, id), _)| id == card_id)
                .map(|(_, c)| c.clone()))
        }

        async fn save_card(&self, board_id: &str, card: &KanbanCard) -> PhoenixResult<()> {
            if self
                .refuse_verified_evidence
                .load(std::sync::atomic::Ordering::Relaxed)
                && card
                    .evidence
                    .as_deref()
                    .is_some_and(|evidence| evidence.contains("ticket_execution"))
            {
                return Err(phoenix_core::PhoenixError::Storage(
                    "fixture evidence write failure".into(),
                ));
            }
            let mut map = self.cards.lock().unwrap();
            map.insert((board_id.to_string(), card.id.clone()), card.clone());
            Ok(())
        }

        async fn delete_card(&self, card_id: &str) -> PhoenixResult<()> {
            let mut map = self.cards.lock().unwrap();
            map.retain(|(_, id), _| id != card_id);
            Ok(())
        }

        async fn log_event(&self, event: &BoardEvent) -> PhoenixResult<()> {
            self.events.lock().unwrap().push(event.clone());
            Ok(())
        }

        async fn list_events(&self, limit: usize) -> PhoenixResult<Vec<BoardEvent>> {
            let events = self.events.lock().unwrap();
            Ok(events.iter().take(limit).cloned().collect())
        }
    }

    struct StaticExecutor {
        report: WorkerReport,
    }

    #[async_trait]
    impl TicketExecutor for StaticExecutor {
        async fn execute(&self, _ticket: &WorkerTicket) -> WorkerReport {
            self.report.clone()
        }
    }

    fn make_card(shadow: bool) -> SuggestionCard {
        SuggestionCard {
            id: "sugg_1".to_string(),
            title: "Fix broken migration".to_string(),
            description: "Migration 004 failed on startup".to_string(),
            source_event_id: "run-failed:mig4".to_string(),
            recommended_action: "Open thread".to_string(),
            autonomy_level: AutonomyLevel::L2Recommend,
            confidence: 0.85,
            status: SuggestionStatus::Pending,
            created_at: Utc::now(),
            snoozed_until: None,
            priority: 80.0,
            score_version: 1,
            rationale: "migration failed".to_string(),
            evidence: vec![EvidenceItem::new("ci", "mig4", "exit code 1", 0.9)],
            expires_at: None,
            signal_kind: Some("run_failed".to_string()),
            shadow,
            policy_version: 2,
        }
    }

    #[tokio::test]
    async fn dispatcher_maps_verdict_and_priority_and_refuses_shadow() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo));
        let dispatcher = KanbanCardDispatcher::new(service.clone(), "main", "phoenix.proactive");

        let shadow_card = make_card(true);
        let shadow_ctx =
            DispatchContext::new("run-failed:mig4", "run_failed", "suggest", 80.0, 2, true);
        assert!(dispatcher
            .dispatch(&shadow_card, &shadow_ctx)
            .await
            .is_err());

        let card = make_card(false);
        let ctx = DispatchContext::new("run-failed:mig4", "run_failed", "suggest", 80.0, 2, false);
        dispatcher.dispatch(&card, &ctx).await.unwrap();

        let ctx_ask = DispatchContext::new("approval:1", "approval_waiting", "ask", 40.0, 2, false);
        dispatcher.dispatch(&card, &ctx_ask).await.unwrap();

        let cards = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(cards.len(), 2);
        let ready = cards
            .iter()
            .find(|c| c.status == CardStatus::Ready)
            .unwrap();
        assert_eq!(ready.priority, CardPriority::Urgent);
        assert!(ready
            .description
            .as_deref()
            .unwrap()
            .contains("[proactive] card=sugg_1 signature=run-failed:mig4 kind=run_failed"));

        let approval = cards
            .iter()
            .find(|c| c.status == CardStatus::Approval)
            .unwrap();
        assert_eq!(approval.priority, CardPriority::Medium);
    }

    #[tokio::test]
    async fn worker_claims_ready_card_moves_to_review_and_records_feedback() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo));
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));

        let dispatcher = KanbanCardDispatcher::new(service.clone(), "main", "phoenix.proactive")
            .with_default_assignee("coder-bot");
        let card = make_card(false);
        let ctx = DispatchContext::new("run-failed:mig4", "run_failed", "suggest", 60.0, 1, false);
        dispatcher.dispatch(&card, &ctx).await.unwrap();

        let executor = Arc::new(StaticExecutor {
            report: WorkerReport {
                outcome: WorkerOutcome::Ready,
                summary: "Patched migration 004 and verified tests".to_string(),
                evidence: Some(
                    "{\"signal_kind\":\"run_failed\",\"commit\":\"abc1234\"}".to_string(),
                ),
                progress: Some(1.0),
            },
        });
        let worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".to_string(),
                bot_name: "coder-bot".to_string(),
                poll_seconds: 1,
                claim_unassigned: false,
                ..Default::default()
            },
            executor,
            Some(engine.clone()),
        );

        let worked = worker.work_next().await.unwrap();
        assert!(worked);

        let cards = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].status, CardStatus::Review);
        assert_eq!(cards[0].progress, Some(1.0));

        for _ in 0..5 {
            engine
                .record_feedback(
                    SignalKind::RunFailed,
                    phoenix_proactive::FeedbackDecision::Accept,
                    "t",
                )
                .await;
        }
        let sens = engine.sensitivity_handle();
        let model = sens.read().await;
        assert!(model.accept_probability(SignalKind::RunFailed) > 0.5);
    }

    #[tokio::test]
    async fn worker_respects_claim_unassigned_and_handles_failed_outcome() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo));

        service
            .create_card(
                "main",
                "Unassigned task",
                Some("desc".to_string()),
                Some(CardStatus::Ready),
                None,
                Some(CardPriority::High),
                "operator",
            )
            .await
            .unwrap();

        let failing_exec = Arc::new(StaticExecutor {
            report: WorkerReport {
                outcome: WorkerOutcome::Failed,
                summary: "compiler error E0308".to_string(),
                evidence: None,
                progress: Some(0.2),
            },
        });

        let strict_worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".to_string(),
                bot_name: "bot-a".to_string(),
                poll_seconds: 1,
                claim_unassigned: false,
                ..Default::default()
            },
            failing_exec.clone(),
            None,
        );
        assert!(!strict_worker.work_next().await.unwrap());

        let open_worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".to_string(),
                bot_name: "bot-a".to_string(),
                poll_seconds: 1,
                claim_unassigned: true,
                ..Default::default()
            },
            failing_exec,
            None,
        );
        assert!(open_worker.work_next().await.unwrap());

        let cards = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(cards[0].status, CardStatus::Blocked);
        assert!(cards[0]
            .history
            .iter()
            .any(|h| h.text.contains("failed: compiler error E0308")));
    }

    struct CountingExecutor(std::sync::atomic::AtomicUsize);

    #[async_trait]
    impl TicketExecutor for CountingExecutor {
        async fn execute(&self, _ticket: &WorkerTicket) -> WorkerReport {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            WorkerReport {
                outcome: WorkerOutcome::Ready,
                summary: "Unverified model completion claim".into(),
                evidence: Some("{\"passed\":true}".into()),
                progress: Some(1.0),
            }
        }
    }

    struct ReceiptExecutor {
        run_id: phoenix_core::RunId,
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl TicketExecutor for ReceiptExecutor {
        async fn execute(&self, ticket: &WorkerTicket) -> WorkerReport {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut evidence = ticket
                .evidence
                .as_deref()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                .unwrap_or_else(|| serde_json::json!({}));
            if let Some(object) = evidence.as_object_mut() {
                object.insert("run_id".into(), serde_json::json!(self.run_id.to_string()));
            }
            WorkerReport {
                outcome: WorkerOutcome::Ready,
                summary: "The agent produced a real turn".into(),
                evidence: serde_json::to_string(&evidence).ok(),
                progress: None,
            }
        }
    }

    struct DurableReceiptFixture {
        receipt: Mutex<Option<DurableRunReceipt>>,
    }

    #[async_trait]
    impl DurableRunReceiptStore for DurableReceiptFixture {
        async fn load_receipt(
            &self,
            _owner_id: &str,
            _run_id: &phoenix_core::RunId,
        ) -> std::result::Result<Option<DurableRunReceipt>, String> {
            Ok(self.receipt.lock().unwrap().clone())
        }
    }

    fn durable_receipt(run_id: phoenix_core::RunId, ticket: &WorkerTicket) -> DurableRunReceipt {
        DurableRunReceipt {
            run_id,
            state: "completed".into(),
            terminal: true,
            prompt_digest: prompt_digest(&ticket_execution_prompt(ticket)),
            assistant_steps: 1,
        }
    }

    #[tokio::test]
    async fn a_durable_receipt_runs_the_executor_once_and_moves_the_card_to_review() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo));
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));
        let card = service
            .create_card(
                "main",
                "Requires actual work",
                None,
                Some(CardStatus::Ready),
                None,
                Some(CardPriority::High),
                "operator",
            )
            .await
            .unwrap();
        let run_id = phoenix_core::RunId::new();
        let ticket = WorkerTicket {
            card_id: card.id.clone(),
            board_id: "main".into(),
            title: card.title.clone(),
            description: card.description.clone(),
            evidence: card.evidence.clone(),
        };
        let executor = Arc::new(ReceiptExecutor {
            run_id,
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let verifier = DurableReceiptTicketReportVerifier::new(
            "local",
            Arc::new(DurableReceiptFixture {
                receipt: Mutex::new(Some(durable_receipt(run_id, &ticket))),
            }),
        );
        let worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".into(),
                bot_name: "bot-a".into(),
                claim_unassigned: true,
                ..Default::default()
            },
            executor.clone(),
            Some(engine.clone()),
        )
        .with_report_verifier(Arc::new(verifier));
        assert!(worker.work_next().await.unwrap());
        assert_eq!(executor.calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        let saved = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(saved[0].status, CardStatus::Review);
        assert!(saved[0]
            .evidence
            .as_deref()
            .unwrap()
            .contains(&run_id.to_string()));
        assert!(saved[0]
            .history
            .iter()
            .any(|event| event.text.contains("The agent produced a real turn")));
    }

    #[tokio::test]
    async fn a_missing_durable_receipt_parks_the_card_after_execution_without_reward() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo));
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));
        service
            .create_card(
                "main",
                "No receipt exists",
                None,
                Some(CardStatus::Ready),
                None,
                Some(CardPriority::High),
                "operator",
            )
            .await
            .unwrap();
        let executor = Arc::new(ReceiptExecutor {
            run_id: phoenix_core::RunId::new(),
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let before = engine
            .sensitivity_handle()
            .read()
            .await
            .accept_probability(SignalKind::Custom);
        let verifier = DurableReceiptTicketReportVerifier::new(
            "local",
            Arc::new(DurableReceiptFixture {
                receipt: Mutex::new(None),
            }),
        );
        let worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".into(),
                bot_name: "bot-a".into(),
                claim_unassigned: true,
                ..Default::default()
            },
            executor.clone(),
            Some(engine.clone()),
        )
        .with_report_verifier(Arc::new(verifier));
        assert!(worker.work_next().await.unwrap());
        assert_eq!(executor.calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        let saved = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(saved[0].status, CardStatus::Blocked);
        assert!(saved[0]
            .history
            .iter()
            .any(|event| event.text.contains("no durable run receipt")));
        assert_eq!(
            engine
                .sensitivity_handle()
                .read()
                .await
                .accept_probability(SignalKind::Custom),
            before
        );
    }

    struct HostReceiptVerifier;

    #[async_trait]
    impl TicketReportVerifier for HostReceiptVerifier {
        async fn preflight(&self, _ticket: &WorkerTicket) -> Result<(), String> {
            Ok(())
        }
        async fn verify(
            &self,
            ticket: &WorkerTicket,
            _draft: &WorkerReport,
        ) -> Result<VerifiedTicketReport, String> {
            Ok(VerifiedTicketReport {
                board_id: ticket.board_id.clone(),
                card_id: ticket.card_id.clone(),
                run_id: phoenix_core::RunId::new(),
                checked_criteria: 1,
                summary: "Host receipt verified".into(),
                evidence: serde_json::json!({"passed":true,"criterion":"fixture"}),
                progress: None,
            })
        }
    }

    #[tokio::test]
    async fn a_host_verified_report_preserves_unmeasured_progress_on_the_saved_card() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo));
        service
            .create_card(
                "main",
                "Verified task",
                None,
                Some(CardStatus::Ready),
                None,
                Some(CardPriority::High),
                "operator",
            )
            .await
            .unwrap();
        let worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".into(),
                claim_unassigned: true,
                ..Default::default()
            },
            Arc::new(CountingExecutor(std::sync::atomic::AtomicUsize::new(0))),
            None,
        )
        .with_report_verifier(Arc::new(HostReceiptVerifier));
        assert!(worker.work_next().await.unwrap());
        let saved = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(saved[0].status, CardStatus::Review);
        assert_eq!(saved[0].progress, None);
        assert!(saved[0]
            .evidence
            .as_deref()
            .unwrap()
            .contains("ticket_execution"));
    }

    #[tokio::test]
    async fn evidence_write_failure_does_not_promote_a_card_to_review_or_reward_success() {
        let repo = Arc::new(InMemoryKanbanRepo::default());
        let service = Arc::new(KanbanService::new(repo.clone()));
        service
            .create_card(
                "main",
                "Receipt write must succeed",
                None,
                Some(CardStatus::Ready),
                None,
                Some(CardPriority::High),
                "operator",
            )
            .await
            .unwrap();
        repo.refuse_verified_evidence
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let engine = Arc::new(ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(ProactiveConfig::default())),
            Arc::new(RwLock::new(SensitivityModel::default())),
        ));
        let before = engine
            .sensitivity_handle()
            .read()
            .await
            .accept_probability(SignalKind::Custom);
        let worker = TicketWorker::new(
            service.clone(),
            TicketWorkerConfig {
                board_id: "main".into(),
                claim_unassigned: true,
                ..Default::default()
            },
            Arc::new(CountingExecutor(std::sync::atomic::AtomicUsize::new(0))),
            Some(engine.clone()),
        )
        .with_report_verifier(Arc::new(HostReceiptVerifier));
        assert!(worker
            .work_next()
            .await
            .unwrap_err()
            .contains("fixture evidence write failure"));
        let saved = service.list_cards("main", None, None).await.unwrap();
        assert_eq!(saved[0].status, CardStatus::InProgress);
        assert_eq!(saved[0].progress, None);
        assert_eq!(
            engine
                .sensitivity_handle()
                .read()
                .await
                .accept_probability(SignalKind::Custom),
            before
        );
    }
}
