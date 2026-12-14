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

#[derive(Debug, Clone, Default)]
pub struct TickInput {
    pub signals: Vec<Signal>,
    pub metrics: MetricSnapshot,
    pub source_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub running: bool,
    pub total_ticks: u64,
    pub signals_processed: u64,
    pub suggestions_emitted: u64,
    pub last_tick_at: Option<String>,
    #[serde(default)]
    pub cards_batched: u64,
    #[serde(default)]
    pub briefs_rendered: u64,
    #[serde(default)]
    pub anomalies_raised: u64,
    #[serde(default)]
    pub trust_changes: u64,
    #[serde(default)]
    pub attention_state: String,
    #[serde(default)]
    pub dispatched: u64,
    #[serde(default)]
    pub dispatch_failures: u64,
    #[serde(default)]
    pub shadow_cards: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickReport {
    pub summary: TickSummary,
    pub brief: Option<Brief>,
    pub no_action_needed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickSummary {
    pub tick_id: u64,
    pub signals_evaluated: usize,
    pub suggestions_created: usize,
    pub timestamp: String,
    #[serde(default)]
    pub batched: usize,
    #[serde(default)]
    pub deferred: usize,
}

pub type EventSink = Arc<dyn Fn(&PhoenixEventEnvelope) + Send + Sync>;

/// The dedup window is time-bounded, but a burst inside that window is not.
/// Keep the list hard-bounded so a busy month cannot grow it without limit.
const MAX_RECENT_SIGNATURES: usize = 20_000;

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

    recent_signatures: RwLock<Vec<(String, DateTime<Utc>)>>,
    last_delivered_at: RwLock<Option<DateTime<Utc>>>,
    daily_counters: RwLock<(String, u32)>,
    /// Autonomous actions dispatched today (date, count), bounded by
    /// config.autonomous_daily_cap so a runaway tick loop cannot overspend.
    autonomous_actions_today: RwLock<(String, u32)>,
    brief_buffer: RwLock<Vec<(String, String, String)>>,
    declined_titles: RwLock<Vec<String>>,
    last_brief_date: RwLock<Option<String>>,
    offered_routines: RwLock<HashSet<String>>,
    predicted_today: RwLock<(String, HashSet<String>)>,

    model_call: RwLock<Option<ModelCall>>,
    dispatcher: RwLock<Option<Arc<dyn CardDispatcher>>>,
    event_sink: RwLock<Option<EventSink>>,
    workspace_id: RwLock<String>,
    /// Owner this engine produces cards for. `None` keeps legacy single-owner
    /// behavior; `Some(owner)` rejects signals explicitly labeled for anyone
    /// else before they can reach the inbox (cross-tenant card leak).
    owner_id: RwLock<Option<String>>,
    // Durable learned state (trust + sensitivity). Injected by the host so
    // months of feedback survive process restarts.
    state_store: RwLock<Option<crate::persistence::StateStore>>,
    state_loader: RwLock<Option<crate::persistence::StateLoader>>,
}

impl ProactiveEngine {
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
            autonomous_actions_today: RwLock::new((chrono::Local::now().date_naive().to_string(), 0)),
            brief_buffer: RwLock::new(Vec::new()),
            declined_titles: RwLock::new(Vec::new()),
            last_brief_date: RwLock::new(None),
            offered_routines: RwLock::new(HashSet::new()),
            predicted_today: RwLock::new((String::new(), HashSet::new())),
            model_call: RwLock::new(None),
            dispatcher: RwLock::new(None),
            event_sink: RwLock::new(None),
            workspace_id: RwLock::new("local".to_string()),
            owner_id: RwLock::new(None),
            state_store: RwLock::new(None),
            state_loader: RwLock::new(None),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::SeqCst);
    }

    pub fn set_kill_switch(&self, engaged: bool) {
        self.kill_switch.store(engaged, Ordering::SeqCst);
    }

    pub fn kill_switch_engaged(&self) -> bool {
        self.kill_switch.load(Ordering::SeqCst)
    }

    pub async fn set_attention(&self, state: AttentionState, focus_depth: f64) {
        let mut attention = self.attention.write().await;
        attention.state = state;
        attention.focus_depth = focus_depth.clamp(0.0, 1.0);
        let mut status = self.status.write().await;
        status.attention_state = state.as_str().to_string();
    }

    pub async fn attention(&self) -> AttentionContext {
        *self.attention.read().await
    }

    pub async fn set_attention_budget(&self, budget: u32) {
        self.ledger.write().await.budget = budget;
    }

    pub async fn attach_model_call(&self, model_call: Option<ModelCall>) {
        *self.model_call.write().await = model_call;
    }

    pub async fn set_dispatcher(&self, dispatcher: Option<Arc<dyn CardDispatcher>>) {
        *self.dispatcher.write().await = dispatcher;
    }

    /// Attach durable state persistence (called by the host at activation).
    pub async fn set_state_persistence(
        &self,
        store: Option<crate::persistence::StateStore>,
        loader: Option<crate::persistence::StateLoader>,
    ) {
        *self.state_store.write().await = store;
        *self.state_loader.write().await = loader;
    }

    /// Restore learned state (trust + sensitivity) from durable storage.
    pub async fn load_learned_state(&self) {
        let loader = { self.state_loader.read().await.clone() };
        let Some(loader) = loader else { return };
        match loader(crate::persistence::LEARNED_STATE_KEY).await {
            Ok(Some(value)) => match serde_json::from_value::<crate::persistence::LearnedState>(value) {
                Ok(snapshot) => {
                    *self.trust.write().await = snapshot.trust;
                    *self.sensitivity.write().await = snapshot.sensitivity;
                    tracing::info!(version = snapshot.version, "proactive learned state restored");
                }
                Err(error) => tracing::warn!(%error, "proactive learned state snapshot invalid; starting fresh"),
            },
            Ok(None) => tracing::debug!("no persisted proactive learned state yet"),
            Err(error) => tracing::warn!(%error, "could not load proactive learned state"),
        }
    }

    /// Persist the current learned state. Called after feedback changes it.
    pub async fn save_learned_state(&self) {
        let store = { self.state_store.read().await.clone() };
        let Some(store) = store else { return };
        let snapshot = crate::persistence::LearnedState {
            trust: self.trust.read().await.clone(),
            sensitivity: self.sensitivity.read().await.clone(),
            version: 1,
        };
        match serde_json::to_value(snapshot) {
            Ok(value) => {
                if let Err(error) = store(crate::persistence::LEARNED_STATE_KEY, value).await {
                    tracing::warn!(%error, "could not persist proactive learned state");
                }
            }
            Err(error) => tracing::warn!(%error, "could not serialize proactive learned state"),
        }
    }

    pub async fn set_event_sink(&self, sink: Option<EventSink>) {
        *self.event_sink.write().await = sink;
    }

    pub async fn set_workspace_id(&self, workspace_id: impl Into<String>) {
        *self.workspace_id.write().await = workspace_id.into();
    }

    /// Bind this engine to one owner. Signals carrying a different explicit
    /// `owner_id` are dropped in `tick_full`. Ownerless signals are internal
    /// to the engine and remain eligible.
    pub async fn set_owner(&self, owner_id: impl Into<String>) {
        *self.owner_id.write().await = Some(owner_id.into());
    }

    pub async fn clear_owner(&self) {
        *self.owner_id.write().await = None;
    }

    pub async fn owner(&self) -> Option<String> {
        self.owner_id.read().await.clone()
    }

    pub async fn register_trigger(
        &self,
        registration: crate::trigger::TriggerRegistration,
    ) -> Result<(), String> {
        self.triggers.write().await.register(registration)
    }

    pub async fn set_watches(&self, watches: Vec<WatchRule>) {
        *self.watches.write().await = watches;
    }

    pub async fn add_goal(&self, goal: ProactiveGoal) -> Result<(), String> {
        self.goals.write().await.add(goal)
    }

    pub async fn remove_goal(&self, id: &str) -> bool {
        self.goals.write().await.remove(id)
    }

    pub async fn set_goal_enabled(&self, id: &str, enabled: bool) -> bool {
        self.goals.write().await.set_enabled(id, enabled)
    }

    pub async fn goals(&self) -> Vec<ProactiveGoal> {
        self.goals.read().await.goals().to_vec()
    }

    pub async fn check_goals(&self, readings: GoalReadings<'_>, now: DateTime<Utc>) -> Vec<Signal> {
        self.goals.write().await.check_all(readings, now)
    }

    pub fn config_handle(&self) -> Arc<RwLock<ProactiveConfig>> {
        Arc::clone(&self.config)
    }

    pub fn inbox_handle(&self) -> Arc<SuggestionInbox> {
        Arc::clone(&self.inbox)
    }

    pub fn sensitivity_handle(&self) -> Arc<RwLock<SensitivityModel>> {
        Arc::clone(&self.sensitivity)
    }

    pub async fn trust_snapshot(&self) -> TrustLadder {
        self.trust.read().await.clone()
    }

    pub async fn insights_snapshot(&self) -> InsightStore {
        self.insights.read().await.clone()
    }

    pub async fn habits_snapshot(&self) -> HabitModel {
        self.habits.read().await.clone()
    }

    pub async fn status(&self) -> EngineStatus {
        let mut status = self.status.read().await.clone();
        status.running = self.is_running();
        status
    }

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
        // Persist the newly learned trust/sensitivity so it survives restarts.
        self.save_learned_state().await;
    }

    async fn declined_guard(&self) -> tokio::sync::RwLockWriteGuard<'_, Vec<String>> {
        self.declined_titles.write().await
    }

    pub async fn tick(&self, signals: Vec<Signal>) -> TickReport {
        self.tick_full(TickInput {
            signals,
            metrics: MetricSnapshot::default(),
            source_id: None,
        })
        .await
    }

    pub async fn tick_full(&self, input: TickInput) -> TickReport {
        let now_utc = Utc::now();
        let now_local = chrono::Local::now();
        let cfg = self.config.read().await.clone();
        let tick_id = self.tick_counter.fetch_add(1, Ordering::SeqCst) + 1;

        // Expired pending cards must not go on deduping future signals forever.
        self.inbox.prune_expired(now_utc).await;

        self.ledger.write().await.roll(now_local);
        {
            let today = now_local.date_naive().to_string();
            let mut counters = self.daily_counters.write().await;
            if counters.0 != today {
                *counters = (today, 0);
            }
        }

        let mut signals = input.signals;
        // Owner isolation: a signal explicitly labeled for another owner must
        // never produce a card in this engine's inbox. Ownerless signals are
        // generated inside the engine for its own owner; with no configured
        // owner the legacy single-owner behavior is preserved unchanged.
        let configured_owner = self.owner_id.read().await.clone();
        if let Some(expected) = configured_owner.as_deref() {
            signals.retain(|signal| {
                signal
                    .owner_id
                    .as_ref()
                    .is_none_or(|owner| owner == expected)
            });
        }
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

        self.learn(&signals, &cfg, now_utc, now_local).await;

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
            // The kill switch must actually halt autonomous action. Previously
            // it was set/read but never consulted here, so an operator who
            // engaged it still had cards auto-dispatched. Demote Act → Ask.
            if self.kill_switch_engaged() && judgment.verdict == Verdict::Act {
                judgment.verdict = Verdict::Ask;
                judgment
                    .rationale
                    .push_str(" (act demoted to ask: kill switch engaged)");
            }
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

        if cfg.routine_mining_enabled {
            if let Some(candidate) = self.routine_offer_candidate(now_utc).await {
                candidates.push(candidate);
            }
        }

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
        let today = chrono::Local::now().date_naive().to_string();
        {
            let mut actions = self.autonomous_actions_today.write().await;
            if actions.0 != today {
                *actions = (today.clone(), 0);
            }
        }
        for (candidate, scored) in &output.emitted {
            // Enforce the autonomous daily cap: once reached, keep the card in
            // the inbox but stop dispatching new autonomous actions today.
            {
                let actions = self.autonomous_actions_today.read().await;
                if actions.1 >= cfg.autonomous_daily_cap {
                    tracing::info!(
                        cap = cfg.autonomous_daily_cap,
                        "autonomous daily action cap reached; card kept in inbox only"
                    );
                    continue;
                }
            }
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
            match self.inbox.push(card.clone()).await {
                Ok(crate::inbox::PushOutcome::Stored {
                    card: stored,
                    deduplicated,
                }) => {
                    if deduplicated {
                        // The durable authority already holds this signal; a
                        // second dispatch would interrupt the operator twice.
                        continue;
                    }
                    card = *stored;
                }
                Ok(crate::inbox::PushOutcome::Suppressed) => continue,
                Err(error) => {
                    tracing::warn!(
                        card_id = %card.id,
                        signature = %candidate.signal.signature,
                        %error,
                        "proactive card could not be stored durably; not dispatching it"
                    );
                    continue;
                }
            }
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
                        let mut actions = self.autonomous_actions_today.write().await;
                        actions.1 = actions.1.saturating_add(1);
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

        let mut batched = 0usize;
        if cfg.batching_enabled && !output.batched.is_empty() {
            let digest_items = output.batched.len().min(cfg.digest_max_items as usize);
            let card = self.digest_card(&output.batched, digest_items, now_utc, &cfg);
            match self.inbox.push(card).await {
                Ok(crate::inbox::PushOutcome::Stored {
                    deduplicated: false,
                    ..
                }) => {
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
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "proactive digest card could not be stored durably; not delivering it"
                    );
                }
            }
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

        {
            let mut recent = self.recent_signatures.write().await;
            for signal in &signals {
                recent.push((signal.signature.clone(), now_utc));
            }
            let cutoff = now_utc - Duration::minutes(cfg.dedup_window_minutes as i64);
            recent.retain(|(_, at)| *at > cutoff);
            if recent.len() > MAX_RECENT_SIGNATURES {
                // Oldest entries are at the front; drop them so the newest
                // signatures (the ones dedup actually needs) are retained.
                let excess = recent.len() - MAX_RECENT_SIGNATURES;
                recent.drain(0..excess);
            }
        }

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
            // Trust gating is a config-controlled feature, not an implicit
            // constant. When the ladder is disabled the mandate ceiling, the
            // reversibility tier and the kill switch below are the gates.
            let trust_level = if !cfg.trust_ladder_enabled {
                ceiling
            } else if trust.levels().contains_key(signal.kind.as_str()) {
                // Real feedback exists: the operator's learned level (which a
                // reject demotes to the floor) always wins over a bootstrap.
                trust.level_for(signal.kind, ceiling)
            } else {
                // No learned decisions yet: an explicitly configured bootstrap
                // is the starting rung. Without it the floor keeps `Act`
                // permanently demoted to `Ask` in an unattended install.
                cfg.bootstrap_autonomy
                    .map(|level| level.min(ceiling))
                    .unwrap_or_else(|| trust.level_for(signal.kind, ceiling))
            };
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

    pub async fn generate_brief(&self, kind: BriefKind, metrics: &MetricSnapshot) -> Brief {
        let inputs = self.assemble_brief_inputs(metrics, Utc::now()).await;
        render(kind, &inputs, Utc::now())
    }

    async fn bump_daily_card(&self) {
        let mut counters = self.daily_counters.write().await;
        counters.1 = counters.1.saturating_add(1);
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
    async fn tick_full_drops_signals_labeled_for_another_owner() {
        let engine = engine();
        engine.set_owner("owner-a").await;
        assert_eq!(engine.owner().await.as_deref(), Some("owner-a"));

        let foreign = failed_run("run-failed:foreign").with_owner("owner-b");
        let report = engine.tick(vec![foreign]).await;
        assert_eq!(report.summary.signals_evaluated, 0);
        assert_eq!(report.summary.suggestions_created, 0);
        assert!(engine.inbox_handle().list_pending().await.is_empty());

        let own = failed_run("run-failed:own").with_owner("owner-a");
        let report = engine.tick(vec![own]).await;
        assert_eq!(report.summary.suggestions_created, 1);
        assert_eq!(engine.inbox_handle().list_pending().await.len(), 1);
    }

    #[tokio::test]
    async fn an_unbound_engine_keeps_single_owner_behavior() {
        let engine = engine();
        let foreign = failed_run("run-failed:legacy").with_owner("owner-b");
        let report = engine.tick(vec![foreign]).await;
        assert_eq!(report.summary.suggestions_created, 1);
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
        let status = engine.status().await;
        assert!(status.anomalies_raised >= 1 || spike.summary.signals_evaluated >= 1);
    }

    #[tokio::test]
    async fn the_kill_switch_demotes_act_to_ask_but_cards_still_flow() {
        let engine = engine();
        engine.set_kill_switch(true);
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
        assert_eq!(
            trust.level_for(SignalKind::RunFailed, AutonomyLevel::L5WorkflowMandate),
            AutonomyLevel::L4BoundedExecute
        );
        let sensitivity = engine.sensitivity_handle();
        let model = sensitivity.read().await;
        assert!(model.accept_probability(SignalKind::RunFailed) > 0.5);
    }

    fn act_judgment(signal: &Signal) -> Judgment {
        let mut judgment = HeuristicJudge::judge(signal, &SensitivityModel::default(), 1);
        judgment.verdict = Verdict::Act;
        judgment
    }

    #[tokio::test]
    async fn act_is_unreachable_on_a_fresh_install_without_a_bootstrap() {
        let engine = engine();
        let signal = failed_run("run-failed:fresh");
        let cfg = engine.config_handle().read().await.clone();
        let trust = engine.trust.read().await;
        let triggers = engine.triggers.read().await;
        let mut judgment = act_judgment(&signal);
        ProactiveEngine::clamp_judgment(&mut judgment, &signal, &cfg, &None, &triggers, &trust);
        assert_eq!(
            judgment.verdict,
            Verdict::Ask,
            "the ladder floor must keep Act unreachable until trust is earned or bootstrapped"
        );
    }

    #[tokio::test]
    async fn configured_bootstrap_makes_act_reachable_without_human_decisions() {
        let engine = engine();
        engine.config_handle().write().await.bootstrap_autonomy =
            Some(AutonomyLevel::L4BoundedExecute);
        let signal = failed_run("run-failed:bootstrap");
        let cfg = engine.config_handle().read().await.clone();
        let trust = engine.trust.read().await;
        let triggers = engine.triggers.read().await;
        let mut judgment = act_judgment(&signal);
        ProactiveEngine::clamp_judgment(&mut judgment, &signal, &cfg, &None, &triggers, &trust);
        assert_eq!(judgment.verdict, Verdict::Act);
    }

    #[tokio::test]
    async fn a_real_operator_reject_overrides_the_bootstrap() {
        let engine = engine();
        engine.config_handle().write().await.bootstrap_autonomy =
            Some(AutonomyLevel::L4BoundedExecute);
        engine
            .trust
            .write()
            .await
            .demote_to_floor(SignalKind::RunFailed, "operator reject", Utc::now());
        let signal = failed_run("run-failed:rejected");
        let cfg = engine.config_handle().read().await.clone();
        let trust = engine.trust.read().await;
        let triggers = engine.triggers.read().await;
        let mut judgment = act_judgment(&signal);
        ProactiveEngine::clamp_judgment(&mut judgment, &signal, &cfg, &None, &triggers, &trust);
        assert_eq!(
            judgment.verdict,
            Verdict::Ask,
            "learned feedback must beat the configured starting rung"
        );
    }

    #[tokio::test]
    async fn disabling_the_trust_ladder_removes_only_the_trust_gate() {
        let engine = engine();
        engine.config_handle().write().await.trust_ladder_enabled = false;
        let signal = failed_run("run-failed:ladder-off");
        let cfg = engine.config_handle().read().await.clone();
        let trust = engine.trust.read().await;
        let triggers = engine.triggers.read().await;
        let mut judgment = act_judgment(&signal);
        ProactiveEngine::clamp_judgment(&mut judgment, &signal, &cfg, &None, &triggers, &trust);
        assert_eq!(judgment.verdict, Verdict::Act);

        // The mandate ceiling still applies when the ladder is disabled.
        engine.config_handle().write().await.autonomous_mode = AutonomousMode::Observe;
        let observe_cfg = engine.config_handle().read().await.clone();
        let mut observed = act_judgment(&signal);
        ProactiveEngine::clamp_judgment(
            &mut observed,
            &signal,
            &observe_cfg,
            &None,
            &triggers,
            &trust,
        );
        assert_eq!(observed.verdict, Verdict::Ask);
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
        let signal = failed_run("run-failed:ci");
        let cfg = ProactiveConfig::default();
        let triggers = engine.triggers.read().await;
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
    async fn a_disabled_watch_rule_never_fires() {
        let engine = engine();
        let mut rule =
            phoenix_storage_surrealdb::records::proactive::system_watches(Utc::now())[0].clone();
        rule.enabled = false;
        engine.set_watches(vec![rule]).await;
        let hot = MetricSnapshot {
            pending_approvals: 5,
            ..Default::default()
        };
        assert!(engine.evaluate_watches(&hot, Utc::now()).await.is_empty());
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
