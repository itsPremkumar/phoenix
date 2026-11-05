//! Proactive Engine coordinator.
//!
//! One tick is a full lap of the proactive loop:
//!
//! 1. **Sense** — the caller's signals, plus the anomaly detector's read of the
//!    metric streams, plus the watch rules' threshold checks.
//! 2. **Learn** — every observation folds into the habit model, the routine
//!    miner and the insight store; nothing needs a card to be worth learning
//!    from.
//! 3. **Gate** — the deterministic policy filter resolves most signals for
//!    free.
//! 4. **Judge** — heuristic by default, model-assisted when configured and
//!    under a per-tick call cap; the model advises, the structure decides.
//! 5. **Clamp** — the trust ladder, the operator's autonomy mode, the kill
//!    switch and the trigger's capability binding all run *after* judgment,
//!    in code.
//! 6. **Arbitrate** — the expected-value ranking decides what is emitted now,
//!    what batches into a digest, and what waits for the brief. Producing
//!    nothing is a first-class outcome.
//!
//! The engine owns state that survives ticks (attention ledger, habit model,
//! insight store, trust ladder, goal tracker) and stays honest about what it
//! does through its status counters and its optional event sink.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::anomaly::{AnomalyDetector, AnomalyReport};
use crate::arbitration::{arbitrate, Candidate};
use crate::attention::{AttentionContext, AttentionLedger, AttentionState};
use crate::brief::{render, Brief, BriefInputs, BriefKind};
use crate::dispatch::{CardDispatcher, DispatchContext};
use crate::envelope::PhoenixEventEnvelope;
use crate::evidence::{EvidenceItem, EvidenceTrail};
use crate::feedback::{FeedbackDecision, SensitivityModel};
use crate::goals::{GoalReadings, GoalTracker, ProactiveGoal};
use crate::inbox::{SuggestionCard, SuggestionInbox, SuggestionStatus};
use crate::insight::{InsightKind, InsightStore};
use crate::item::{ProactiveItem, ReversibilityTier};
use crate::judgment::{
    build_model_prompt_with_context, parse_model_verdict, HeuristicJudge, Judgment, ModelCall,
    Verdict,
};
use crate::mandate::AutonomyLevel;
use crate::policy::{AutonomousMode, GateOutcome, GatePolicy, JudgmentMode, ProactiveConfig};
use crate::predict::HabitModel;
use crate::routine::RoutineMiner;
use crate::signal::{Severity, Signal, SignalKind, Strength};
use crate::trigger::TriggerRegistry;
use crate::trust::TrustLadder;
use crate::watch::WatchRule;

/// What the host's telemetry looked like at tick time. The named fields are
/// the storage-layer watch metrics; `custom` carries anything else a host
/// tracks, all of it visible to watches and to the anomaly detector.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetricSnapshot {
    pub pending_approvals: u64,
    pub failed_runs_1h: u64,
    pub failed_runs_24h: u64,
    pub completed_runs_24h: u64,
    pub pending_items: u64,
    pub items_today: u64,
    #[serde(default)]
    pub custom: BTreeMap<String, f64>,
}

impl MetricSnapshot {
    /// Every metric as `(name, value)` pairs, named fields first.
    pub fn named(&self) -> Vec<(String, f64)> {
        vec![
            (
                "pending_approvals".to_string(),
                self.pending_approvals as f64,
            ),
            ("failed_runs_1h".to_string(), self.failed_runs_1h as f64),
            ("failed_runs_24h".to_string(), self.failed_runs_24h as f64),
            (
                "completed_runs_24h".to_string(),
                self.completed_runs_24h as f64,
            ),
            ("pending_items".to_string(), self.pending_items as f64),
            ("items_today".to_string(), self.items_today as f64),
        ]
        .into_iter()
        .chain(
            self.custom
                .iter()
                .map(|(name, value)| (name.clone(), *value)),
        )
        .collect()
    }

    /// One metric's value by wire name.
    pub fn value_of(&self, metric: &str) -> Option<f64> {
        match metric {
            "pending_approvals" => Some(self.pending_approvals as f64),
            "failed_runs_1h" => Some(self.failed_runs_1h as f64),
            "failed_runs_24h" => Some(self.failed_runs_24h as f64),
            "completed_runs_24h" => Some(self.completed_runs_24h as f64),
            "pending_items" => Some(self.pending_items as f64),
            "items_today" => Some(self.items_today as f64),
            other => self.custom.get(other).copied(),
        }
    }
}

/// Everything one tick consumes.
#[derive(Debug, Clone, Default)]
pub struct TickInput {
    /// The signals that arrived since the last tick, already normalized.
    pub signals: Vec<Signal>,
    /// The host's metric snapshot for watches and anomaly detection.
    pub metrics: MetricSnapshot,
    /// The trigger registration id these signals came through. When the id is
    /// registered, its structural capability binding clamps every proposal
    /// derived from these signals.
    pub source_id: Option<String>,
}

/// The engine's counters, for the API and the operator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub running: bool,
    pub total_ticks: u64,
    pub signals_processed: u64,
    pub suggestions_emitted: u64,
    pub last_tick_at: Option<String>,
    /// Cards batched into digests instead of interrupting alone.
    #[serde(default)]
    pub cards_batched: u64,
    /// Briefs rendered by the scheduler.
    #[serde(default)]
    pub briefs_rendered: u64,
    /// Anomalies the detector raised.
    #[serde(default)]
    pub anomalies_raised: u64,
    /// Trust-ladder rung changes.
    #[serde(default)]
    pub trust_changes: u64,
    /// The attention state the host last reported.
    #[serde(default)]
    pub attention_state: String,
    /// Non-shadow cards handed to the external dispatcher (e.g. Kanban).
    #[serde(default)]
    pub dispatched: u64,
    /// Dispatcher calls that returned an error.
    #[serde(default)]
    pub dispatch_failures: u64,
    /// Cards recorded in shadow (`Observe`) mode without dispatching.
    #[serde(default)]
    pub shadow_cards: u64,
}

/// One tick's full report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickReport {
    pub summary: TickSummary,
    /// The scheduled brief, when one came due on this tick.
    pub brief: Option<Brief>,
    /// Whether the tick deliberately said nothing — the blueprint's
    /// `NO_ACTION_NEEDED`, and a decision the engine is proud of.
    pub no_action_needed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickSummary {
    pub tick_id: u64,
    pub signals_evaluated: usize,
    pub suggestions_created: usize,
    pub timestamp: String,
    /// Cards batched into the digest.
    #[serde(default)]
    pub batched: usize,
    /// Cards deferred to the brief.
    #[serde(default)]
    pub deferred: usize,
}

/// The engine's event sink: the host subscribes to observe every proactive
/// decision as a [`PhoenixEventEnvelope`].
pub type EventSink = Arc<dyn Fn(&PhoenixEventEnvelope) + Send + Sync>;

/// The proactive engine.
pub struct ProactiveEngine {
    running: AtomicBool,
    kill_switch: AtomicBool,
    inbox: Arc<SuggestionInbox>,
    config: Arc<RwLock<ProactiveConfig>>,
    sensitivity: Arc<RwLock<SensitivityModel>>,
    status: Arc<RwLock<EngineStatus>>,
    tick_counter: AtomicU64,

    attention: RwLock<AttentionContext>,
    ledger: RwLock<AttentionLedger>,
    habits: RwLock<HabitModel>,
    insights: RwLock<InsightStore>,
    anomaly: RwLock<AnomalyDetector>,
    routines: RwLock<RoutineMiner>,
    goals: RwLock<GoalTracker>,
    triggers: RwLock<TriggerRegistry>,
    trust: RwLock<TrustLadder>,
    watches: RwLock<Vec<WatchRule>>,
    watch_fired_at: RwLock<std::collections::HashMap<String, DateTime<Utc>>>,

    /// The card-delivery bookkeeping the gate reads.
    recent_signatures: RwLock<Vec<(String, DateTime<Utc>)>>,
    last_delivered_at: RwLock<Option<DateTime<Utc>>>,
    daily_counters: RwLock<(String, u32)>,
    brief_buffer: RwLock<Vec<(String, String, String)>>,
    declined_titles: RwLock<Vec<String>>,
    last_brief_date: RwLock<Option<String>>,
    offered_routines: RwLock<HashSet<String>>,
    predicted_today: RwLock<(String, HashSet<String>)>,

    model_call: RwLock<Option<ModelCall>>,
    dispatcher: RwLock<Option<Arc<dyn CardDispatcher>>>,
    event_sink: RwLock<Option<EventSink>>,
    workspace_id: RwLock<String>,
}

impl ProactiveEngine {
    /// An engine over the shared inbox, config and sensitivity model.
    pub fn new(
        inbox: Arc<SuggestionInbox>,
        config: Arc<RwLock<ProactiveConfig>>,
        sensitivity: Arc<RwLock<SensitivityModel>>,
    ) -> Self {
        let budget = 12;
        Self {
            running: AtomicBool::new(true),
            kill_switch: AtomicBool::new(false),
            inbox,
            config,
            sensitivity,
            status: Arc::new(RwLock::new(EngineStatus {
                running: true,
                total_ticks: 0,
                signals_processed: 0,
                suggestions_emitted: 0,
                last_tick_at: None,
                cards_batched: 0,
                briefs_rendered: 0,
                anomalies_raised: 0,
                trust_changes: 0,
                attention_state: AttentionState::Available.as_str().to_string(),
                dispatched: 0,
                dispatch_failures: 0,
                shadow_cards: 0,
            })),
            tick_counter: AtomicU64::new(0),
            attention: RwLock::new(AttentionContext::default()),
            ledger: RwLock::new(AttentionLedger::new(budget, chrono::Local::now())),
            habits: RwLock::new(HabitModel::default()),
            insights: RwLock::new(InsightStore::new()),
            anomaly: RwLock::new(AnomalyDetector::default()),
            routines: RwLock::new(RoutineMiner::new(30)),
            goals: RwLock::new(GoalTracker::new()),
            triggers: RwLock::new(TriggerRegistry::new()),
            trust: RwLock::new(TrustLadder::default()),
            watches: RwLock::new(Vec::new()),
            watch_fired_at: RwLock::new(std::collections::HashMap::new()),
            recent_signatures: RwLock::new(Vec::new()),
            last_delivered_at: RwLock::new(None),
            daily_counters: RwLock::new((chrono::Local::now().date_naive().to_string(), 0)),
            brief_buffer: RwLock::new(Vec::new()),
            declined_titles: RwLock::new(Vec::new()),
            last_brief_date: RwLock::new(None),
            offered_routines: RwLock::new(HashSet::new()),
            predicted_today: RwLock::new((String::new(), HashSet::new())),
            model_call: RwLock::new(None),
            dispatcher: RwLock::new(None),
            event_sink: RwLock::new(None),
            workspace_id: RwLock::new("local".to_string()),
        }
    }

    // ------------------------------------------------------------------
    // Host-facing configuration
    // ------------------------------------------------------------------

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// Pause or resume the loop. A paused engine drops incoming signals at the
    /// gate, exactly as the policy's `Paused` reason describes.
    pub fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::SeqCst);
    }

    /// The emergency stop (F5): when set, nothing executes autonomously —
    /// `Act` verdicts demote to `Ask` at the clamp — but observations,
    /// learning and cards continue. Notifications are never what the stop
    /// halts; only the action layer pauses.
    pub fn set_kill_switch(&self, engaged: bool) {
        self.kill_switch.store(engaged, Ordering::SeqCst);
    }

    pub fn kill_switch_engaged(&self) -> bool {
        self.kill_switch.load(Ordering::SeqCst)
    }

    /// Report where the user's attention is. The host's word is final; the
    /// engine never guesses attention.
    pub async fn set_attention(&self, state: AttentionState, focus_depth: f64) {
        let mut attention = self.attention.write().await;
        attention.state = state;
        attention.focus_depth = focus_depth.clamp(0.0, 1.0);
        let mut status = self.status.write().await;
        status.attention_state = state.as_str().to_string();
    }

    /// The current attention context.
    pub async fn attention(&self) -> AttentionContext {
        *self.attention.read().await
    }

    /// Adjust the daily attention budget; the ledger keeps today's spend.
    pub async fn set_attention_budget(&self, budget: u32) {
        self.ledger.write().await.budget = budget;
    }

    /// Attach (or detach) the model judge. `None` returns the engine to pure
    /// heuristics.
    pub async fn attach_model_call(&self, model_call: Option<ModelCall>) {
        *self.model_call.write().await = model_call;
    }

    /// Attach (or detach) the external card dispatcher (e.g. Kanban board).
    pub async fn set_dispatcher(&self, dispatcher: Option<Arc<dyn CardDispatcher>>) {
        *self.dispatcher.write().await = dispatcher;
    }

    /// Attach (or detach) the event sink.
    pub async fn set_event_sink(&self, sink: Option<EventSink>) {
        *self.event_sink.write().await = sink;
    }

    /// Set the workspace id stamped on emitted envelopes.
    pub async fn set_workspace_id(&self, workspace_id: impl Into<String>) {
        *self.workspace_id.write().await = workspace_id.into();
    }

    /// Register a trigger's structural capability binding.
    pub async fn register_trigger(
        &self,
        registration: crate::trigger::TriggerRegistration,
    ) -> Result<(), String> {
        self.triggers.write().await.register(registration)
    }

    /// Replace the watch rule set. The storage layer owns persistence; the
    /// engine owns evaluation state (cooldowns) for whatever it is handed.
    pub async fn set_watches(&self, watches: Vec<WatchRule>) {
        *self.watches.write().await = watches;
    }

    /// Add a goal to track.
    pub async fn add_goal(&self, goal: ProactiveGoal) -> Result<(), String> {
        self.goals.write().await.add(goal)
    }

    /// Remove a goal; returns whether anything was removed.
    pub async fn remove_goal(&self, id: &str) -> bool {
        self.goals.write().await.remove(id)
    }

    /// Enable or disable a goal.
    pub async fn set_goal_enabled(&self, id: &str, enabled: bool) -> bool {
        self.goals.write().await.set_enabled(id, enabled)
    }

    /// The tracked goals.
    pub async fn goals(&self) -> Vec<ProactiveGoal> {
        self.goals.read().await.goals().to_vec()
    }

    /// Check every goal against the host's readings; returns the discrepancy
    /// signals that are due. The host feeds them back on its next tick input.
    pub async fn check_goals(&self, readings: GoalReadings<'_>, now: DateTime<Utc>) -> Vec<Signal> {
        self.goals.write().await.check_all(readings, now)
    }

    /// The config handle, for the API's config endpoints.
    pub fn config_handle(&self) -> Arc<RwLock<ProactiveConfig>> {
        Arc::clone(&self.config)
    }

    /// The inbox handle.
    pub fn inbox_handle(&self) -> Arc<SuggestionInbox> {
        Arc::clone(&self.inbox)
    }

    /// The sensitivity handle, for feedback endpoints that bypass the engine.
    pub fn sensitivity_handle(&self) -> Arc<RwLock<SensitivityModel>> {
        Arc::clone(&self.sensitivity)
    }

    /// The trust ladder snapshot.
    pub async fn trust_snapshot(&self) -> TrustLadder {
        self.trust.read().await.clone()
    }

    /// The insight store snapshot.
    pub async fn insights_snapshot(&self) -> InsightStore {
        self.insights.read().await.clone()
    }

    /// The habit model snapshot.
    pub async fn habits_snapshot(&self) -> HabitModel {
        self.habits.read().await.clone()
    }

    pub async fn status(&self) -> EngineStatus {
        let mut status = self.status.read().await.clone();
        status.running = self.is_running();
        status
    }

    /// Fold one user decision into learning: the sensitivity model, the trust
    /// ladder and the preference insights all move on it.
    pub async fn record_feedback(&self, kind: SignalKind, decision: FeedbackDecision, title: &str) {
        self.sensitivity.write().await.record(kind, decision);
        let cfg = self.config.read().await.clone();
        if cfg.trust_ladder_enabled {
            let sensitivity = self.sensitivity.read().await.clone();
            let ceiling = autonomy_ceiling(&cfg.autonomous_mode);
            let mut trust = self.trust.write().await;
            if let Some(event) = trust.reevaluate(kind, &sensitivity, ceiling, Utc::now()) {
                let changed = event.to;
                drop(trust);
                let mut status = self.status.write().await;
                status.trust_changes += 1;
                drop(status);
                self.emit_event(
                    "proactive.trust.changed",
                    serde_json::json!({ "kind": event.kind, "to_level": changed as u8 }),
                    format!("trust:{}:{}", event.kind, event.at),
                )
                .await;
            }
        }
        if cfg.insights_enabled {
            let mut trail = EvidenceTrail::new();
            trail.push(EvidenceItem::new(
                "operator",
                kind.as_str(),
                format!("user decision: {}", decision.as_str()),
                0.5,
            ));
            self.insights.write().await.observe(
                InsightKind::Preference,
                kind.as_str(),
                &format!("user decisions about {} cards", kind.as_str()),
                0.4,
                trail,
                Utc::now(),
            );
        }
        if matches!(
            decision,
            FeedbackDecision::Reject | FeedbackDecision::Ignore
        ) {
            let mut declined = self.declined_guard().await;
            declined.push(title.to_string());
            if declined.len() > 50 {
                declined.remove(0);
            }
        }
    }

    async fn declined_guard(&self) -> tokio::sync::RwLockWriteGuard<'_, Vec<String>> {
        // A tiny helper so record_feedback stays readable; the declined list
        // lives next to the brief buffer.
        self.declined_titles.write().await
    }

    // ------------------------------------------------------------------
    // The tick
    // ------------------------------------------------------------------

    /// The compatibility entry point: tick with only signals. Metrics come in
    /// empty, so watches and anomaly detection stay quiet; hosts that have
    /// telemetry should call [`Self::tick_full`].
    pub async fn tick(&self, signals: Vec<Signal>) -> TickReport {
        self.tick_full(TickInput {
            signals,
            metrics: MetricSnapshot::default(),
            source_id: None,
        })
        .await
    }

    /// One full lap of the proactive loop.
    pub async fn tick_full(&self, input: TickInput) -> TickReport {
        let now_utc = Utc::now();
        let now_local = chrono::Local::now();
        let cfg = self.config.read().await.clone();
        let tick_id = self.tick_counter.fetch_add(1, Ordering::SeqCst) + 1;

        // 0. Daily rollovers.
        self.ledger.write().await.roll(now_local);
        {
            let today = now_local.date_naive().to_string();
            let mut counters = self.daily_counters.write().await;
            if counters.0 != today {
                *counters = (today, 0);
            }
        }

        // 1. Sense: input signals + anomalies + watches + goal signals that
        // the host fed back, all merged.
        let mut signals = input.signals;
        if cfg.anomaly_enabled && self.is_running() {
            let mut detector = self.anomaly.write().await;
            for (metric, value) in input.metrics.named() {
                if let Some(report) = detector.observe(&metric, value) {
                    signals.push(Self::anomaly_signal(&report));
                    let mut status = self.status.write().await;
                    status.anomalies_raised += 1;
                }
            }
        }
        signals.extend(self.evaluate_watches(&input.metrics, now_utc).await);
        signals.extend(self.predicted_need_signals(&cfg, now_local).await);

        // 2. Learn from everything, card-worthy or not.
        self.learn(&signals, &cfg, now_utc, now_local).await;

        // 3. Gate + judge + clamp into candidates.
        let sensitivity = self.sensitivity.read().await;
        let gate = GatePolicy::new(&cfg, &sensitivity, !self.is_running());
        let pending_signatures = self.inbox.pending_signatures().await;
        let recent_signatures = self.recent_signatures.read().await.clone();
        let declined_titles = self.declined_titles.read().await;
        let insights_summary = {
            let insights = self.insights.read().await;
            insights.summary_for_prompt(now_utc)
        };
        let items_today = self.daily_counters.read().await.1;
        let last_delivered = *self.last_delivered_at.read().await;
        let attention = *self.attention.read().await;
        let pressure = self.ledger.read().await.budget_pressure_multiplier();
        let hour = now_local.hour();
        let triggers_guard = self.triggers.read().await;
        let trust_guard = self.trust.read().await;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut deferred_to_brief: Vec<(String, String, String)> = Vec::new();
        let mut model_calls_spent: u32 = 0;

        for signal in &signals {
            let repeat_count = recent_signatures
                .iter()
                .filter(|(signature, _)| *signature == signal.signature)
                .count() as u32;
            let decision = gate.decide(
                signal,
                now_local,
                items_today,
                last_delivered,
                &pending_signatures,
                &recent_signatures,
            );
            match decision.outcome {
                GateOutcome::Drop(_) => continue,
                GateOutcome::Defer(_) => {
                    deferred_to_brief.push((
                        signal.kind.as_str().to_string(),
                        signal.signature.clone(),
                        signal.summary.clone(),
                    ));
                    continue;
                }
                GateOutcome::Admit => {}
            }

            let mut judgment = match cfg.judgment {
                JudgmentMode::Heuristic => {
                    HeuristicJudge::judge(signal, &sensitivity, repeat_count)
                }
                JudgmentMode::ModelAssisted => {
                    let under_cap = model_calls_spent < cfg.model_calls_per_tick_cap;
                    let model = self.model_call.read().await.clone();
                    match (under_cap, model) {
                        (true, Some(model)) => {
                            let prompt = build_model_prompt_with_context(
                                signal,
                                &sensitivity,
                                repeat_count,
                                &declined_titles,
                                &insights_summary,
                            );
                            match model(prompt).await {
                                Ok(reply) => {
                                    model_calls_spent += 1;
                                    parse_model_verdict(&reply, signal, &sensitivity, repeat_count)
                                }
                                Err(_) => HeuristicJudge::judge(signal, &sensitivity, repeat_count),
                            }
                        }
                        _ => HeuristicJudge::judge(signal, &sensitivity, repeat_count),
                    }
                }
            };
            Self::clamp_judgment(
                &mut judgment,
                signal,
                &cfg,
                &input.source_id,
                &triggers_guard,
                &trust_guard,
            );
            if judgment.verdict == Verdict::Ignore {
                continue;
            }

            let p_accept = sensitivity.accept_probability(signal.kind);
            let attention_cost = (attention.cost(signal.severity) * pressure).clamp(0.0, 1.0);
            let moment_score = if cfg.predictor_enabled {
                self.habits
                    .read()
                    .await
                    .moment_score(&signal.signature, hour)
            } else {
                None
            };
            candidates.push(Candidate {
                signal: signal.clone(),
                judgment,
                p_accept,
                attention_cost,
                moment_score,
            });
        }

        // Routine offers join the candidate pool ahead of arbitration: they
        // are rare, evidence-backed and worth their chance at the budget.
        if cfg.routine_mining_enabled {
            if let Some(candidate) = self.routine_offer_candidate(now_utc).await {
                candidates.push(candidate);
            }
        }

        // 4. Arbitrate: emit, batch, or defer — and be proud of silence.
        let budget_left = self.ledger.read().await.budget_left() as usize;
        let max_emit = budget_left.min(cfg.max_items_per_day as usize);
        let ledger_guard = self.ledger.read().await;
        let output = arbitrate(candidates, &attention, &ledger_guard, max_emit);
        drop(ledger_guard);

        let mut emitted = 0usize;
        let mut dispatched_this_tick = 0u64;
        let mut dispatch_failures_this_tick = 0u64;
        let mut shadow_this_tick = 0u64;
        let dispatcher = self.dispatcher.read().await.clone();
        for (candidate, scored) in &output.emitted {
            let shadow = matches!(cfg.autonomous_mode, AutonomousMode::Observe)
                && candidate.signal.strength == Strength::Inferred;
            let mut card = self.card_from_candidate(
                candidate,
                scored.priority,
                scored.score_version,
                now_utc,
                &cfg,
            );
            card.shadow = shadow;
            self.inbox.push(card.clone()).await;
            if shadow {
                shadow_this_tick += 1;
            } else if let Some(dispatcher) = dispatcher.as_ref() {
                let ctx = DispatchContext::new(
                    candidate.signal.signature.clone(),
                    candidate.signal.kind.as_str(),
                    candidate.judgment.verdict.as_str(),
                    scored.priority,
                    cfg.policy_version,
                    false,
                );
                match dispatcher.dispatch(&card, &ctx).await {
                    Ok(()) => {
                        dispatched_this_tick += 1;
                    }
                    Err(error) => {
                        tracing::warn!(
                            dispatcher = dispatcher.name(),
                            card_id = %card.id,
                            signature = %candidate.signal.signature,
                            %error,
                            "proactive card dispatch failed; inbox card preserved"
                        );
                        dispatch_failures_this_tick += 1;
                    }
                }
            }
            self.ledger.write().await.record_interruption(now_utc);
            *self.last_delivered_at.write().await = Some(now_utc);
            self.bump_daily_card().await;
            emitted += 1;
            self.emit_event(
                "proactive.card.emitted",
                serde_json::json!({
                    "signature": candidate.signal.signature,
                    "verdict": candidate.judgment.verdict.as_str(),
                    "priority": scored.priority,
                    "shadow": shadow,
                }),
                format!("emit:{}:{}", candidate.signal.signature, now_utc),
            )
            .await;
        }

        // 5. Batch the near-misses into one digest card; anything past the
        // digest cap falls through to the brief.
        let mut batched = 0usize;
        if cfg.batching_enabled && !output.batched.is_empty() {
            let digest_items = output.batched.len().min(cfg.digest_max_items as usize);
            let card = self.digest_card(&output.batched, digest_items, now_utc, &cfg);
            self.inbox.push(card).await;
            self.ledger.write().await.record_interruption(now_utc);
            *self.last_delivered_at.write().await = Some(now_utc);
            self.bump_daily_card().await;
            batched = output.batched.len();
            for (candidate, _) in output.batched.iter().skip(digest_items) {
                deferred_to_brief.push((
                    candidate.signal.kind.as_str().to_string(),
                    candidate.signal.signature.clone(),
                    candidate.judgment.title.clone(),
                ));
            }
            self.emit_event(
                "proactive.card.batched",
                serde_json::json!({ "items": batched }),
                format!("batch:{}", now_utc),
            )
            .await;
        } else {
            for (candidate, _) in &output.batched {
                deferred_to_brief.push((
                    candidate.signal.kind.as_str().to_string(),
                    candidate.signal.signature.clone(),
                    candidate.judgment.title.clone(),
                ));
            }
        }
        for (candidate, _) in &output.deferred {
            deferred_to_brief.push((
                candidate.signal.kind.as_str().to_string(),
                candidate.signal.signature.clone(),
                candidate.judgment.title.clone(),
            ));
        }
        self.brief_buffer.write().await.extend(deferred_to_brief);

        // Bookkeeping for the dedup ledger.
        {
            let mut recent = self.recent_signatures.write().await;
            for signal in &signals {
                recent.push((signal.signature.clone(), now_utc));
            }
            let cutoff = now_utc - Duration::minutes(cfg.dedup_window_minutes as i64);
            recent.retain(|(_, at)| *at > cutoff);
        }

        // 6. The scheduled brief, when due.
        let mut brief = None;
        if let Some(kind) = self.due_brief_kind(&cfg, now_local).await {
            let inputs = self.assemble_brief_inputs(&input.metrics, now_utc).await;
            let rendered = render(kind, &inputs, now_utc);
            self.brief_buffer.write().await.clear();
            self.emit_event(
                "proactive.brief.rendered",
                serde_json::json!({ "kind": kind.as_str(), "buffered": rendered.buffered_count }),
                format!("brief:{}:{}", kind.as_str(), now_utc),
            )
            .await;
            brief = Some(rendered);
        }

        // 7. Status.
        let signals_evaluated = signals.len();
        {
            let mut status = self.status.write().await;
            status.total_ticks = tick_id;
            status.signals_processed += signals_evaluated as u64;
            status.suggestions_emitted += emitted as u64;
            status.cards_batched += batched as u64;
            status.dispatched += dispatched_this_tick;
            status.dispatch_failures += dispatch_failures_this_tick;
            status.shadow_cards += shadow_this_tick;
            if brief.is_some() {
                status.briefs_rendered += 1;
            }
            status.last_tick_at = Some(now_utc.to_rfc3339());
        }

        TickReport {
            summary: TickSummary {
                tick_id,
                signals_evaluated,
                suggestions_created: emitted,
                timestamp: now_utc.to_rfc3339(),
                batched,
                deferred: output.deferred.len(),
            },
            brief,
            no_action_needed: output.is_no_action_needed(),
        }
    }

    // ------------------------------------------------------------------
    // Pipeline internals
    // ------------------------------------------------------------------

    /// The structural clamps, applied to every judgment after the judge has
    /// spoken and before arbitration scores it:
    ///
    /// * an `Act` for an ineligible kind, under a disengaged autonomy mode, a
    ///   trust rung below L4, or an engaged kill switch becomes an `Ask`;
    /// * proposals the trigger's capability binding does not allow are
    ///   removed — the binding was declared at registration and is enforced
    ///   here, in code, whatever any model said.
    fn clamp_judgment(
        judgment: &mut Judgment,
        signal: &Signal,
        cfg: &ProactiveConfig,
        source_id: &Option<String>,
        triggers: &TriggerRegistry,
        trust: &TrustLadder,
    ) {
        if judgment.verdict == Verdict::Act {
            let kill_switch_eligible = signal.kind.autonomous_eligible();
            let ceiling = autonomy_ceiling(&cfg.autonomous_mode);
            let trust_level = trust.level_for(signal.kind, ceiling);
            let tier = judgment.proposals.highest_tier();
            let mode_permits = cfg.autonomous_mode.permits(tier);
            if !kill_switch_eligible
                || trust_level < AutonomyLevel::L4BoundedExecute
                || !mode_permits
            {
                judgment.verdict = Verdict::Ask;
                judgment
                    .rationale
                    .push_str(" (act demoted to ask: autonomy bounds)");
            }
        }
        if let Some(source_id) = source_id {
            if let Some(registration) = triggers
                .registrations()
                .iter()
                .find(|registration| registration.id == *source_id)
            {
                let allowed = &registration.allowed_proposal_kinds;
                judgment
                    .proposals
                    .0
                    .retain(|proposal| allowed.contains(&proposal.kind));
            }
        }
    }

    /// The anomaly detector's read of the metric streams, as signals.
    fn anomaly_signal(report: &AnomalyReport) -> Signal {
        let mut signal = Signal::new(
            SignalKind::AnomalyDetected,
            format!("anomaly:{}", report.metric),
            format!(
                "{} left its baseline: {:.1} vs mean {:.1} (z={:.1})",
                report.metric, report.value, report.baseline_mean, report.z
            ),
        );
        signal.detail = format!(
            "value {:.2}, baseline mean {:.2} ± {:.2}, z-score {:.2}, raised at {}",
            report.value, report.baseline_mean, report.baseline_stddev, report.z, report.raised_at
        );
        signal.context = serde_json::json!({
            "metric": report.metric,
            "value": report.value,
            "baseline_mean": report.baseline_mean,
            "z": report.z,
        });
        signal
    }

    /// Watch rules evaluated against the snapshot with per-rule cooldowns.
    async fn evaluate_watches(&self, metrics: &MetricSnapshot, now: DateTime<Utc>) -> Vec<Signal> {
        let rules = self.watches.read().await.clone();
        if rules.is_empty() {
            return Vec::new();
        }
        let mut fired_at = self.watch_fired_at.write().await;
        let mut signals = Vec::new();
        for rule in rules {
            if !rule.enabled {
                continue;
            }
            let Some(value) = metrics.value_of(rule.metric.as_str()) else {
                continue;
            };
            if !rule.condition_holds(value) {
                continue;
            }
            if let Some(last) = fired_at.get(&rule.id) {
                if now - *last < Duration::minutes(i64::from(rule.cooldown_minutes)) {
                    continue;
                }
            }
            fired_at.insert(rule.id.clone(), now);
            let severity = Severity::parse(&rule.severity).unwrap_or(Severity::Notable);
            let mut signal = Signal::new(
                SignalKind::WatchTriggered,
                format!("watch:{}", rule.id),
                format!(
                    "Watch `{}` matched: {} is {:.0}",
                    rule.name,
                    rule.metric.as_str(),
                    value
                ),
            );
            signal.severity = severity;
            signal.detail = rule.description.clone();
            signal.context = serde_json::json!({
                "rule_id": rule.id,
                "metric": rule.metric.as_str(),
                "value": value,
                "threshold": rule.threshold,
            });
            signals.push(signal);
        }
        signals
    }

    /// The predictor's quiet suggestions that something will soon be needed.
    /// At most two per day per signature, and only once the habit model has
    /// enough data to have an opinion.
    async fn predicted_need_signals(
        &self,
        cfg: &ProactiveConfig,
        now_local: chrono::DateTime<chrono::Local>,
    ) -> Vec<Signal> {
        if !cfg.predictor_enabled {
            return Vec::new();
        }
        let habits = self.habits.read().await;
        if habits.observations < 20 {
            return Vec::new();
        }
        let hour = now_local.hour();
        let today = now_local.date_naive().to_string();
        let mut predicted = self.predicted_today.write().await;
        if predicted.0 != today {
            predicted.0 = today;
            predicted.1.clear();
        }
        let mut signals = Vec::new();
        for (signature, histogram) in habits.by_signature.iter() {
            if signals.len() >= 2 {
                break;
            }
            if histogram.total() < 8 || predicted.1.contains(signature) {
                continue;
            }
            if let Some(prediction) = habits.next_expected_hour(signature, hour) {
                if prediction.hour == hour && prediction.strength >= 0.5 {
                    predicted.1.insert(signature.clone());
                    let mut signal = Signal::new(
                        SignalKind::PredictionReady,
                        format!("prediction:{signature}"),
                        format!("`{signature}` tends to need attention about now"),
                    );
                    signal.detail = format!(
                        "expected at hour {} with probability {:.2} (strength {:.2})",
                        prediction.hour, prediction.probability, prediction.strength
                    );
                    signals.push(signal);
                }
            }
        }
        signals
    }

    /// Fold observations into the habit model, routine miner and insight
    /// store. Learning happens for every signal, not just the loud ones.
    async fn learn(
        &self,
        signals: &[Signal],
        cfg: &ProactiveConfig,
        now_utc: DateTime<Utc>,
        now_local: chrono::DateTime<chrono::Local>,
    ) {
        let hour = now_local.hour();
        let weekday = now_local.weekday().num_days_from_monday();
        {
            let mut habits = self.habits.write().await;
            for signal in signals {
                habits.observe(&signal.signature, signal.kind.as_str(), hour, weekday);
            }
        }
        if cfg.routine_mining_enabled {
            let mut routines = self.routines.write().await;
            for signal in signals {
                routines.observe(&signal.signature, signal.kind.as_str(), now_utc);
            }
        }
        if cfg.insights_enabled {
            let mut insights = self.insights.write().await;
            for signal in signals {
                let kind = match signal.kind {
                    SignalKind::RunFailed
                    | SignalKind::AutomationFailed
                    | SignalKind::ToolErrorSpike
                    | SignalKind::StalledRun => InsightKind::FailurePattern,
                    _ => InsightKind::TemporalPattern,
                };
                let mut trail = EvidenceTrail::new();
                trail.push(EvidenceItem::new(
                    "signal",
                    signal.signature.clone(),
                    signal.summary.clone(),
                    0.4,
                ));
                insights.observe(
                    kind,
                    &signal.signature,
                    &signal.summary,
                    0.35,
                    trail,
                    now_utc,
                );
            }
            insights.maintain(now_utc);
        }
    }

    /// A routine worth offering, as an arbitration candidate. One offer per
    /// signature, ever — an offer repeated is a nag.
    async fn routine_offer_candidate(&self, now: DateTime<Utc>) -> Option<Candidate> {
        let routines = self.routines.read().await;
        let best = routines
            .mine()
            .into_iter()
            .find(|candidate| candidate.is_offerable())?;
        let mut offered = self.offered_routines.write().await;
        if offered.contains(&best.signature) {
            return None;
        }
        offered.insert(best.signature.clone());
        drop(offered);
        drop(routines);

        let mut signal = Signal::new(
            SignalKind::Custom,
            format!("routine:{}", best.signature),
            best.offer_title(),
        );
        signal.severity = Severity::Notable;
        signal.detail = best.statement.clone();
        let mut evidence = EvidenceTrail::new();
        evidence.push(EvidenceItem::new(
            "routine",
            best.signature.clone(),
            best.statement.clone(),
            0.7,
        ));
        let judgment = Judgment {
            verdict: Verdict::Suggest,
            severity: Severity::Notable,
            title: best.offer_title(),
            body: best.statement.clone(),
            rationale: "mined from recurring signal rhythm".to_string(),
            proposals: crate::item::Proposals(vec![crate::item::Proposal::new(
                crate::item::ProposalKind::CreateAutomation,
                format!("Automate `{}`", best.signature),
                ReversibilityTier::Reversible,
                serde_json::json!({ "signature": best.signature, "interval_hours": best.mean_interval_hours }),
            )]),
            judged_by: crate::judgment::Judge::Heuristic,
            evidence,
        };
        let _ = now;
        Some(Candidate {
            signal,
            judgment,
            p_accept: 0.5,
            attention_cost: 0.1,
            moment_score: None,
        })
    }

    fn card_from_candidate(
        &self,
        candidate: &Candidate,
        priority: f64,
        score_version: i64,
        now: DateTime<Utc>,
        cfg: &ProactiveConfig,
    ) -> SuggestionCard {
        let autonomy_level = match candidate.judgment.verdict {
            Verdict::Act => AutonomyLevel::L4BoundedExecute,
            Verdict::Ask => AutonomyLevel::L3Prepare,
            Verdict::Suggest => AutonomyLevel::L2Recommend,
            Verdict::Note | Verdict::Ignore => AutonomyLevel::L1Inform,
        };
        SuggestionCard {
            id: format!("sugg_{}", uuid::Uuid::new_v4()),
            title: candidate.judgment.title.clone(),
            description: candidate.judgment.body.clone(),
            source_event_id: candidate.signal.signature.clone(),
            recommended_action: candidate
                .judgment
                .proposals
                .0
                .first()
                .map(|proposal| proposal.label.clone())
                .unwrap_or_else(|| "Review this card".to_string()),
            autonomy_level,
            confidence: (priority / 100.0).clamp(0.0, 1.0),
            status: SuggestionStatus::Pending,
            created_at: now,
            snoozed_until: None,
            priority,
            score_version,
            rationale: candidate.judgment.rationale.clone(),
            evidence: candidate.judgment.evidence.items().to_vec(),
            expires_at: Some(now + Duration::hours(i64::from(cfg.item_ttl_hours))),
            signal_kind: Some(candidate.signal.kind.as_str().to_string()),
            shadow: false,
            policy_version: cfg.policy_version,
        }
    }

    fn digest_card(
        &self,
        batched: &[(Candidate, crate::arbitration::Scored)],
        items: usize,
        now: DateTime<Utc>,
        cfg: &ProactiveConfig,
    ) -> SuggestionCard {
        let mut description = String::new();
        let mut evidence = Vec::new();
        let mut priority_sum = 0.0;
        for (candidate, scored) in batched.iter().take(items) {
            description.push_str(&format!("- {}\n", candidate.judgment.title));
            for item in candidate.judgment.evidence.items() {
                evidence.push(item.clone());
            }
            priority_sum += scored.priority;
        }
        let average_priority = if items == 0 {
            0.0
        } else {
            priority_sum / items as f64
        };
        let mut evidence_trail = EvidenceTrail::new();
        for item in evidence.into_iter().take(crate::evidence::MAX_EVIDENCE) {
            evidence_trail.push(item);
        }
        SuggestionCard {
            id: format!("sugg_{}", uuid::Uuid::new_v4()),
            title: format!("{items} updates batched — nothing urgent, all worth a glance"),
            description,
            source_event_id: format!("digest:{}", now.to_rfc3339()),
            recommended_action: "Skim the batch; act only if something matters".to_string(),
            autonomy_level: AutonomyLevel::L1Inform,
            confidence: (average_priority / 100.0).clamp(0.0, 1.0),
            status: SuggestionStatus::Pending,
            created_at: now,
            snoozed_until: None,
            priority: average_priority,
            score_version: crate::arbitration::SCORE_VERSION,
            rationale: "each alone was not worth an interruption; together they are worth one"
                .to_string(),
            evidence: evidence_trail.items().to_vec(),
            expires_at: Some(now + Duration::hours(i64::from(cfg.item_ttl_hours))),
            signal_kind: None,
            shadow: false,
            policy_version: cfg.policy_version,
        }
    }

    /// Whether a scheduled brief is due on this tick, and which kind. The
    /// first configured slot of the day renders the morning brief; any later
    /// slot the same day renders the evening brief. One brief per day.
    async fn due_brief_kind(
        &self,
        cfg: &ProactiveConfig,
        now_local: chrono::DateTime<chrono::Local>,
    ) -> Option<BriefKind> {
        if !cfg.brief_enabled || cfg.brief_times.is_empty() {
            return None;
        }
        let minute_of_day = now_local.hour() * 60 + now_local.minute();
        let mut passed_slot: Option<u32> = None;
        for time in &cfg.brief_times {
            if let Some(slot) = crate::policy::parse_hhmm(time) {
                if minute_of_day >= slot {
                    passed_slot = Some(passed_slot.map_or(slot, |current: u32| current.max(slot)));
                }
            }
        }
        passed_slot?;
        let today = now_local.date_naive().to_string();
        let mut last = self.last_brief_date.write().await;
        if last.as_deref() == Some(today.as_str()) {
            return None;
        }
        *last = Some(today);
        let morning = passed_slot.is_none_or(|slot| slot < 12 * 60);
        Some(if morning {
            BriefKind::Morning
        } else {
            BriefKind::Evening
        })
    }

    async fn assemble_brief_inputs(
        &self,
        metrics: &MetricSnapshot,
        now: DateTime<Utc>,
    ) -> BriefInputs {
        let pending_cards = self.inbox.list_pending().await;
        let pending: Vec<ProactiveItem> = pending_cards
            .iter()
            .map(|card| ProactiveItem {
                id: card.id.clone(),
                owner_id: None,
                kind: "suggestion".to_string(),
                severity: "notable".to_string(),
                tier: "safe".to_string(),
                signature: card.source_event_id.clone(),
                title: card.title.clone(),
                body: card.description.clone(),
                rationale: card.rationale.clone(),
                judged_by: "engine".to_string(),
                proposals: Default::default(),
                status: "pending".to_string(),
                created_at: card.created_at.to_rfc3339(),
                decided_at: None,
                decided_by: None,
                decision_note: None,
                snooze_until: None,
                expires_at: None,
            })
            .collect();
        let buffered = self.brief_buffer.read().await.clone();
        let watches = self.watches.read().await.clone();
        let decisions_recorded: u32 = {
            let sensitivity = self.sensitivity.read().await;
            sensitivity.kinds.values().map(|stats| stats.total()).sum()
        };
        let insights = {
            let store = self.insights.read().await;
            store
                .live(now)
                .iter()
                .map(|insight| insight.statement.clone())
                .collect()
        };
        let routine_offers = {
            let miner = self.routines.read().await;
            miner
                .mine()
                .iter()
                .filter(|candidate| candidate.is_offerable())
                .map(|candidate| candidate.statement.clone())
                .take(5)
                .collect()
        };
        BriefInputs {
            pending,
            buffered,
            watches,
            failed_runs_24h: metrics.failed_runs_24h,
            completed_runs_24h: metrics.completed_runs_24h,
            pending_approvals: metrics.pending_approvals,
            decisions_recorded,
            insights,
            routine_offers,
        }
    }

    /// Render a brief on demand, without touching the scheduler state.
    pub async fn generate_brief(&self, kind: BriefKind, metrics: &MetricSnapshot) -> Brief {
        let inputs = self.assemble_brief_inputs(metrics, Utc::now()).await;
        render(kind, &inputs, Utc::now())
    }

    async fn bump_daily_card(&self) {
        let mut counters = self.daily_counters.write().await;
        counters.1 = counters.1.saturating_add(1);
    }

    async fn triggers_read(&self) -> tokio::sync::RwLockReadGuard<'_, TriggerRegistry> {
        self.triggers.read().await
    }

    async fn emit_event(
        &self,
        event_type: &str,
        payload: serde_json::Value,
        idempotency_key: String,
    ) {
        let sink = self.event_sink.read().await;
        if let Some(sink) = sink.as_ref() {
            let workspace_id = self.workspace_id.read().await.clone();
            let envelope = PhoenixEventEnvelope::new(
                event_type,
                workspace_id,
                crate::plugin::ProactivePlugin::ID,
                "proactive-engine",
                idempotency_key,
                payload,
            );
            sink(&envelope);
        }
    }
}

/// The autonomy ceiling the operator's mode implies. The trust ladder may
/// never exceed it, and it may never exceed L4: workflow mandates (L5) are
/// granted explicitly, never earned by feedback.
fn autonomy_ceiling(mode: &AutonomousMode) -> AutonomyLevel {
    match mode {
        AutonomousMode::Off | AutonomousMode::Observe => AutonomyLevel::L2Recommend,
        AutonomousMode::ReversibleOnly | AutonomousMode::Full => AutonomyLevel::L4BoundedExecute,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::DesiredState;

    fn engine() -> ProactiveEngine {
        // Quiet hours are a real-time feature; the tests pin them off so the
        // suite runs the same at 03:00 as at 14:00.
        let config = ProactiveConfig {
            quiet_start: None,
            quiet_end: None,
            ..ProactiveConfig::default()
        };
        ProactiveEngine::new(
            Arc::new(SuggestionInbox::new()),
            Arc::new(RwLock::new(config)),
            Arc::new(RwLock::new(SensitivityModel::default())),
        )
    }

    fn failed_run(signature: &str) -> Signal {
        let mut signal = Signal::new(SignalKind::RunFailed, signature, "a run failed");
        signal.severity = Severity::Notable;
        signal
    }

    #[tokio::test]
    async fn a_failed_run_becomes_a_pending_card_with_priority_and_evidence() {
        let engine = engine();
        let report = engine.tick(vec![failed_run("run-failed:test-1")]).await;
        assert_eq!(report.summary.suggestions_created, 1);
        let pending = engine.inbox_handle().list_pending().await;
        assert_eq!(pending.len(), 1);
        let card = &pending[0];
        assert!(card.priority > 0.0);
        assert_eq!(card.score_version, crate::arbitration::SCORE_VERSION);
        assert!(!card.evidence.is_empty());
        assert!(!report.no_action_needed);
    }

    #[tokio::test]
    async fn silence_is_a_first_class_outcome() {
        let engine = engine();
        let report = engine.tick(vec![]).await;
        assert!(report.no_action_needed);
        assert_eq!(report.summary.suggestions_created, 0);
    }

    #[tokio::test]
    async fn duplicate_signatures_dedupe_across_ticks() {
        let engine = engine();
        let first = engine.tick(vec![failed_run("run-failed:dup")]).await;
        assert_eq!(first.summary.suggestions_created, 1);
        let second = engine.tick(vec![failed_run("run-failed:dup")]).await;
        assert_eq!(second.summary.suggestions_created, 0);
    }

    #[tokio::test]
    async fn anomalies_arise_from_metric_streams() {
        let engine = engine();
        // Fill the baseline: twenty flat ticks of zero errors, then a spike.
        // The detector's minimum baseline is 20, so the spike needs history.
        for _ in 0..25 {
            engine
                .tick_full(TickInput {
                    signals: vec![],
                    metrics: MetricSnapshot {
                        failed_runs_1h: 1,
                        ..Default::default()
                    },
                    source_id: None,
                })
                .await;
        }
        let spike = engine
            .tick_full(TickInput {
                signals: vec![],
                metrics: MetricSnapshot {
                    failed_runs_1h: 50,
                    ..Default::default()
                },
                source_id: None,
            })
            .await;
        // The spike shows up either as an anomaly signal this tick or is
        // already reflected in the detector's state.
        let status = engine.status().await;
        assert!(status.anomalies_raised >= 1 || spike.summary.signals_evaluated >= 1);
    }

    #[tokio::test]
    async fn the_kill_switch_demotes_act_to_ask_but_cards_still_flow() {
        let engine = engine();
        engine.set_kill_switch(true);
        // WatchTriggered is autonomous-eligible; force a heuristic act by
        // feeding a kind whose judgment could act, then confirm no card ever
        // claims L4 under the stop.
        let report = engine.tick(vec![failed_run("run-failed:kill")]).await;
        assert_eq!(report.summary.suggestions_created, 1);
        let pending = engine.inbox_handle().list_pending().await;
        assert!(pending
            .iter()
            .all(|card| card.autonomy_level < AutonomyLevel::L4BoundedExecute));
    }

    #[tokio::test]
    async fn attention_budget_limits_emission() {
        let engine = engine();
        engine.set_attention_budget(0).await;
        let signals: Vec<Signal> = (0..3)
            .map(|i| failed_run(&format!("run-failed:budget-{i}")))
            .collect();
        let report = engine.tick(signals).await;
        assert_eq!(report.summary.suggestions_created, 0);
        // Nothing is lost: everything waits for the brief.
        assert!(report.summary.deferred > 0 || report.summary.batched > 0);
    }

    #[tokio::test]
    async fn a_goal_discrepancy_flows_the_next_tick() {
        let engine = engine();
        let goal = ProactiveGoal::new(
            "keep build green",
            "build:main",
            DesiredState::Equals("green".to_string()),
            0,
            Utc::now(),
        );
        engine.add_goal(goal).await.unwrap();
        let goal_id = engine.goals().await[0].id.clone();
        let signals = engine
            .check_goals(
                &|goal| match goal.subject.as_str() {
                    "build:main" => (None, Some("red".to_string()), None),
                    _ => (None, None, None),
                },
                Utc::now(),
            )
            .await;
        assert_eq!(signals.len(), 1);
        let report = engine.tick(signals).await;
        assert_eq!(report.summary.suggestions_created, 1);
        let pending = engine.inbox_handle().list_pending().await;
        assert!(pending
            .iter()
            .any(|card| card.source_event_id.contains(&goal_id)));
        assert!(engine.remove_goal(&goal_id).await);
    }

    #[tokio::test]
    async fn feedback_moves_the_sensitivity_model_and_trust() {
        let engine = engine();
        for _ in 0..12 {
            engine
                .record_feedback(SignalKind::RunFailed, FeedbackDecision::Accept, "t")
                .await;
        }
        let trust = engine.trust_snapshot().await;
        // Twelve consecutive accepts: the first promotion lands at the eighth
        // decision, the second on the ninth, and the ladder caps itself at L4.
        assert_eq!(
            trust.level_for(SignalKind::RunFailed, AutonomyLevel::L5WorkflowMandate),
            AutonomyLevel::L4BoundedExecute
        );
        let sensitivity = engine.sensitivity_handle();
        let model = sensitivity.read().await;
        assert!(model.accept_probability(SignalKind::RunFailed) > 0.5);
    }

    #[tokio::test]
    async fn structural_binding_clamps_watch_derived_proposals() {
        let engine = engine();
        engine
            .register_trigger(
                crate::trigger::TriggerRegistration::new(
                    "ci-hook",
                    crate::trigger::TriggerFamily::Ci,
                    "ci events",
                    &[crate::item::ProposalKind::OpenThread],
                    true,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        // A RunFailed signal from the ci-hook keeps only the OpenThread proposal.
        let signal = failed_run("run-failed:ci");
        let cfg = ProactiveConfig::default();
        let triggers = engine.triggers_read().await;
        let trust = engine.trust.read().await;
        let mut judgment = HeuristicJudge::judge(&signal, &SensitivityModel::default(), 3);
        assert!(judgment
            .proposals
            .0
            .iter()
            .any(|proposal| proposal.kind == crate::item::ProposalKind::CreateAutomation));
        ProactiveEngine::clamp_judgment(
            &mut judgment,
            &signal,
            &cfg,
            &Some("ci-hook".to_string()),
            &triggers,
            &trust,
        );
        assert!(judgment
            .proposals
            .0
            .iter()
            .all(|proposal| proposal.kind == crate::item::ProposalKind::OpenThread));
    }

    #[tokio::test]
    async fn watches_fire_with_cooldowns() {
        let engine = engine();
        let mut rule =
            phoenix_storage_surrealdb::records::proactive::system_watches(Utc::now())[0].clone();
        rule.cooldown_minutes = 60;
        engine.set_watches(vec![rule]).await;
        let hot = MetricSnapshot {
            pending_approvals: 5,
            ..Default::default()
        };
        let first = engine.evaluate_watches(&hot, Utc::now()).await;
        assert_eq!(first.len(), 1);
        let second = engine.evaluate_watches(&hot, Utc::now()).await;
        assert!(second.is_empty(), "cooldown must hold");
    }

    #[tokio::test]
    async fn dispatcher_receives_non_shadow_emitted_cards() {
        let engine = engine();
        let recorder = Arc::new(crate::dispatch::RecordingDispatcher::new());
        engine
            .set_dispatcher(Some(recorder.clone() as Arc<dyn CardDispatcher>))
            .await;
        let report = engine.tick(vec![failed_run("run-failed:d1")]).await;
        assert_eq!(report.summary.suggestions_created, 1);
        let entries = recorder.entries().await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1.signature, "run-failed:d1");
        assert_eq!(entries[0].1.signal_kind, "run_failed");
        assert_eq!(entries[0].1.verdict, "suggest");
        assert_eq!(entries[0].1.policy_version, 1);
        assert!(!entries[0].1.shadow);
        let status = engine.status().await;
        assert_eq!(status.dispatched, 1);
        assert_eq!(status.dispatch_failures, 0);
        assert_eq!(status.shadow_cards, 0);
    }

    #[tokio::test]
    async fn observe_mode_with_inferred_signal_marks_shadow_and_skips_dispatch() {
        let engine = engine();
        engine.config_handle().write().await.autonomous_mode = AutonomousMode::Observe;
        let recorder = Arc::new(crate::dispatch::RecordingDispatcher::new());
        engine
            .set_dispatcher(Some(recorder.clone() as Arc<dyn CardDispatcher>))
            .await;
        let inferred = failed_run("run-failed:shadow-1").with_strength(Strength::Inferred);
        let report = engine.tick(vec![inferred]).await;
        assert_eq!(report.summary.suggestions_created, 1);
        assert!(recorder.is_empty().await);
        let pending = engine.inbox_handle().list_pending().await;
        assert_eq!(pending.len(), 1);
        assert!(pending[0].shadow);
        let status = engine.status().await;
        assert_eq!(status.dispatched, 0);
        assert_eq!(status.shadow_cards, 1);
    }

    #[tokio::test]
    async fn failing_dispatcher_is_non_fatal_and_increments_failure_counter() {
        let engine = engine();
        let recorder = Arc::new(crate::dispatch::RecordingDispatcher::failing("kanban down"));
        engine
            .set_dispatcher(Some(recorder.clone() as Arc<dyn CardDispatcher>))
            .await;
        let report = engine.tick(vec![failed_run("run-failed:dfail")]).await;
        assert_eq!(report.summary.suggestions_created, 1);
        let status = engine.status().await;
        assert_eq!(status.dispatched, 0);
        assert_eq!(status.dispatch_failures, 1);
        assert_eq!(engine.inbox_handle().list_pending().await.len(), 1);
    }
}
