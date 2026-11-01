//! Proactive Engine coordinator.
//!
//! Evaluates incoming changefeed signals, runs judgment gates, and generates
//! proactive suggestions and scheduled briefs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::brief::{render, Brief, BriefInputs, BriefKind};
use crate::feedback::SensitivityModel;
use crate::inbox::{SuggestionCard, SuggestionInbox, SuggestionStatus};
use crate::mandate::AutonomyLevel;
use crate::policy::{GateOutcome, GatePolicy, ProactiveConfig};
use crate::signal::Signal;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub running: bool,
    pub total_ticks: u64,
    pub signals_processed: u64,
    pub suggestions_emitted: u64,
    pub last_tick_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickSummary {
    pub tick_id: u64,
    pub signals_evaluated: usize,
    pub suggestions_created: usize,
    pub timestamp: String,
}

pub struct ProactiveEngine {
    running: AtomicBool,
    inbox: Arc<SuggestionInbox>,
    config: Arc<RwLock<ProactiveConfig>>,
    sensitivity: Arc<RwLock<SensitivityModel>>,
    status: Arc<RwLock<EngineStatus>>,
}

impl ProactiveEngine {
    pub fn new(
        inbox: Arc<SuggestionInbox>,
        config: Arc<RwLock<ProactiveConfig>>,
        sensitivity: Arc<RwLock<SensitivityModel>>,
    ) -> Self {
        Self {
            running: AtomicBool::new(true),
            inbox,
            config,
            sensitivity,
            status: Arc::new(RwLock::new(EngineStatus {
                running: true,
                total_ticks: 0,
                signals_processed: 0,
                suggestions_emitted: 0,
                last_tick_at: None,
            })),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub async fn status(&self) -> EngineStatus {
        let mut st = self.status.read().await.clone();
        st.running = self.is_running();
        st
    }

    pub async fn tick(&self, signals: Vec<Signal>) -> TickSummary {
        let count = signals.len();
        let mut created = 0;
        let now_utc = chrono::Utc::now();
        let now_local = chrono::Local::now();
        let timestamp_str = now_utc.to_rfc3339();

        let cfg = self.config.read().await;
        let sens = self.sensitivity.read().await;
        let paused = !self.is_running();
        let gate = GatePolicy::new(&cfg, &sens, paused);

        for signal in &signals {
            let decision = gate.decide(signal, now_local, 0, None, &[], &[]);
            if matches!(decision.outcome, GateOutcome::Admit) {
                let card = SuggestionCard {
                    id: format!("sugg_{}", uuid::Uuid::new_v4()),
                    title: format!("Event: {}", signal.kind.as_str()),
                    description: signal.summary.clone(),
                    source_event_id: signal.signature.clone(),
                    recommended_action: "Review alert and acknowledge".into(),
                    autonomy_level: AutonomyLevel::L2Recommend,
                    confidence: 0.95,
                    status: SuggestionStatus::Pending,
                    created_at: now_utc,
                    snoozed_until: None,
                };
                self.inbox.push(card).await;
                created += 1;
            }
        }

        let mut st = self.status.write().await;
        st.total_ticks += 1;
        st.signals_processed += count as u64;
        st.suggestions_emitted += created as u64;
        st.last_tick_at = Some(timestamp_str.clone());

        TickSummary {
            tick_id: st.total_ticks,
            signals_evaluated: count,
            suggestions_created: created,
            timestamp: timestamp_str,
        }
    }

    pub async fn generate_brief(&self, kind: BriefKind, inputs: &BriefInputs) -> Brief {
        render(kind, inputs, chrono::Utc::now())
    }
}
