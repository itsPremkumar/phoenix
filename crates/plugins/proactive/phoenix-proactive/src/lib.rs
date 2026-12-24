#![forbid(unsafe_code)]

pub mod anomaly;
pub mod arbitration;
pub mod attention;
pub mod authority;
pub mod board;
pub mod board_signals;
pub mod bot_preferences;
pub mod brief;
pub mod brief_project;
pub mod changefeed;
pub mod dispatch;
pub mod engine;
pub mod envelope;
pub mod evals;
pub mod evidence;
pub mod feedback;
pub mod goals;
pub mod inbox;
pub mod insight;
pub mod item;
pub mod judgment;
pub mod mandate;
pub mod persistence;
pub mod plugin;
pub mod policy;
pub mod predict;
pub mod router;
pub mod routine;
pub mod signal;
pub mod trigger;
pub mod trust;
pub mod watch;

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
pub(crate) use board::FakeBoardSource;

pub use anomaly::{AnomalyDetector, AnomalyReport};
pub use arbitration::{arbitrate, ArbitrationOutput, Candidate, Scored, SCORE_VERSION};
pub use attention::{AttentionContext, AttentionLedger, AttentionState};
pub use authority::{ProactiveReadiness, ProactiveScope, ReadinessReason};
pub use board::{BoardCard, BoardSnapshot, BoardSource, ColumnWip};
pub use bot_preferences::{BotNotificationPreferences, BotPreferenceError, MAX_BOT_ID_LEN};
pub use brief::{Brief, BriefInputs, BriefKind};
pub use brief_project::{ProjectBriefInputs, ProjectBriefMode, ProjectRisk, RiskKind};
pub use changefeed::ChangefeedConsumer;
pub use dispatch::{CardDispatcher, DispatchContext, RecordingDispatcher};
pub use engine::{
    DispatchReport, EngineStatus, EventSink, MetricSnapshot, ProactiveEngine, TickInput,
    TickReport, TickSummary,
};
pub use envelope::{EventActor, PhoenixEventEnvelope};
pub use evals::{classify, replay, Action, Label, Outcome, ReplayCase, ReplayReport};
pub use evidence::{EvidenceItem, EvidenceTrail};
pub use feedback::{FeedbackDecision, SensitivityModel};
pub use goals::{DesiredState, GoalCheck, GoalTracker, ProactiveGoal};
pub use inbox::{PushOutcome, SuggestionCard, SuggestionInbox, SuggestionStatus};
pub use insight::{Insight, InsightKind, InsightStore};
pub use item::{ItemStatus, ProactiveItem, Proposal, ProposalKind, Proposals, ReversibilityTier};
pub use judgment::{Judge, Judgment, ModelCall, Verdict};
pub use mandate::{AutonomyLevel, OperatorMandate};
pub use persistence::{LearnedState, StateLoader, StateStore, LEARNED_STATE_KEY};
pub use phoenix_storage_surrealdb::proactive::{KindDecisionCounts, RunOutcome, WaitingApproval};
pub use plugin::ProactivePlugin;
pub use policy::{
    AdmissionRule, AutonomousMode, Cell, DeferralReason, DropReason, GateOutcome, GatePolicy,
    JudgmentMode, ProactiveConfig,
};
pub use predict::{HabitModel, HourHistogram, Prediction, WeekdayHistogram};
pub use routine::{RoutineCandidate, RoutineMiner};
pub use signal::{Severity, Signal, SignalKind, Strength};
pub use trigger::{TriggerFamily, TriggerRegistration, TriggerRegistry, TriggerSource};
pub use trust::{TrustEvent, TrustLadder};
pub use watch::{WatchMetric, WatchOp, WatchRule};
