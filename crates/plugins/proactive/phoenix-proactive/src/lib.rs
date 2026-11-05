//! The proactive agent engine.
#![allow(unused_imports, dead_code)]
//!
//! An agent that answers when it is asked is a program. This crate is the part of
//! Phoenix that acts without being asked — carefully, observably, and always inside
//! bounds the operator set before the fact.
//!
//! The shape of it is six layers, and each layer exists because the one after it is
//! expensive or irreversible:
//!
//! 1. **Signals** ([`signal`]) — a closed vocabulary of things that happened: a run
//!    failed, an approval is waiting, a watch condition matched, a metric left its
//!    baseline, a goal diverged, a deadline is close. Signals are cheap to produce
//!    and cheap to throw away. The [`trigger`] registry says where signals may come
//!    from and what each source's cards may propose — the structural capability
//!    binding, declared at author time and enforced in code.
//! 2. **The policy gate** ([`policy`]) — a deterministic filter that resolves most
//!    signals without a model call: quiet hours, a dedup ledger, a daily cap, a
//!    minimum gap between interruptions, a severity floor, and the sensitivity the
//!    agent has learned per signal kind. A signal the gate defers is not lost — it
//!    is kept for the next brief.
//! 3. **Judgment** ([`judgment`]) — for the signals that survive the gate, a decision:
//!    ignore it, keep a quiet note, suggest something, ask for permission, or act.
//!    Judgment is heuristic by default and model-assisted when configured, under a
//!    per-tick call budget. A model verdict can never raise a severity, widen the
//!    action set, or unlock a tier the policy forbids — the model advises, the
//!    structure decides. Every judgment carries an [`evidence`] trail.
//! 4. **Arbitration** ([`arbitration`]) — the expected-value decision of what
//!    deserves the user's attention *right now*: the attention cost ([`attention`])
//!    against each candidate's utility, the daily budget, the predictor's opinion
//!    ([`predict`]) about whether this is the right moment. Everything good enough
//!    but not worth an interruption batches; the rest waits for the brief. Silence,
//!    chosen deliberately, is a first-class outcome.
//! 5. **Items and actions** ([`engine`]) — the durable card the user sees, with its
//!    reversibility tier. Autonomous execution is only ever allowed for safe and
//!    reversible actions, under a daily cap, only when the operator turned it on,
//!    only at the trust rung the kind has earned ([`trust`]), and never while the
//!    kill switch is engaged. Everything else becomes a pending card that waits.
//! 6. **Learning** — the user's decisions ([`feedback`]), the unlabeled observations
//!    ([`insight`]), the recurring rhythms ([`routine`]) and the anomaly detector's
//!    baselines ([`anomaly`]) all fold back into the earlier layers, so the agent
//!    that pings too often gets quieter and the agent whose suggestions get accepted
//!    is trusted with more. That loop is the whole difference between a proactive
//!    agent and a nag.
//!
//! The [`evals`] harness replays labeled cases through the real gate and judge and
//! reports the four-outcome confusion matrix (correct detection / false alarm /
//! missed need / non-response), so policy changes are scored offline before they
//! ever interrupt anybody.
//!
//! The durable types — the card, the watch rule, the tables they live in — are owned
//! by [`phoenix_storage_surrealdb::proactive`](phoenix_storage_surrealdb::proactive); this crate owns the
//! behavior. The design borrows from Anthropic's Claude Duet (approval-first actions,
//! a scheduled brief, "message only when it matters"), the AWS signal-activated agent
//! pattern (hot-path filtering, digest aggregation, reversibility tiering, structural
//! capability binding), THUNLP's ProactiveAgent (accept / reject / ignore as the
//! training signal for when to intervene), Horvitz's mixed-initiative principles
//! (expected value against the cost of attention), and Letta's sleep-time compute
//! (background consolidation). It is written down in `docs/PROACTIVE_AGENT.md`.

pub mod anomaly;
pub mod arbitration;
pub mod attention;
pub mod brief;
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
pub mod plugin;
pub mod policy;
pub mod predict;
pub mod router;
pub mod routine;
pub mod signal;
pub mod trigger;
pub mod trust;
pub mod watch;

pub use anomaly::{AnomalyDetector, AnomalyReport};
pub use arbitration::{arbitrate, ArbitrationOutput, Candidate, Scored, SCORE_VERSION};
pub use attention::{AttentionContext, AttentionLedger, AttentionState};
pub use brief::{Brief, BriefInputs, BriefKind};
pub use changefeed::ChangefeedConsumer;
pub use dispatch::{CardDispatcher, DispatchContext, RecordingDispatcher};
pub use engine::{
    EngineStatus, EventSink, MetricSnapshot, ProactiveEngine, TickInput, TickReport, TickSummary,
};
pub use envelope::{EventActor, PhoenixEventEnvelope};
pub use evals::{classify, replay, Action, Label, Outcome, ReplayCase, ReplayReport};
pub use evidence::{EvidenceItem, EvidenceTrail};
pub use feedback::{FeedbackDecision, SensitivityModel};
pub use goals::{DesiredState, GoalCheck, GoalTracker, ProactiveGoal};
pub use inbox::{SuggestionCard, SuggestionInbox, SuggestionStatus};
pub use insight::{Insight, InsightKind, InsightStore};
pub use item::{ItemStatus, ProactiveItem, Proposal, ProposalKind, Proposals, ReversibilityTier};
pub use judgment::{Judge, Judgment, ModelCall, Verdict};
pub use mandate::{AutonomyLevel, OperatorMandate};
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
