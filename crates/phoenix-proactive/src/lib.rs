//! The proactive agent engine.
#![allow(unused_imports, dead_code)]
//!
//! An agent that answers when it is asked is a program. This crate is the part of
//! Phoenix that acts without being asked — carefully, observably, and always inside
//! bounds the operator set before the fact.
//!
//! The shape of it is four layers, and each layer exists because the one after it is
//! expensive or irreversible:
//!
//! 1. **Signals** ([`signal`]) — a closed vocabulary of things that happened: a run
//!    failed, an approval is waiting, a watch condition matched. Signals are cheap
//!    to produce and cheap to throw away.
//! 2. **The policy gate** ([`policy`]) — a deterministic filter that resolves most
//!    signals without a model call: quiet hours, a dedup ledger, a daily cap, a
//!    minimum gap between interruptions, a severity floor, and the sensitivity the
//!    agent has learned per signal kind. A signal the gate defers is not lost — it
//!    is kept for the next brief.
//! 3. **Judgment** ([`judgment`]) — for the signals that survive the gate, a decision:
//!    ignore it, keep a quiet note, suggest something, ask for permission, or act.
//!    Judgment is heuristic by default and model-assisted when configured. A model
//!    verdict can never raise a severity, widen the action set, or unlock a tier the
//!    policy forbids — the model advises, the structure decides.
//! 4. **Items and actions** ([`engine`]) — the durable card the user sees, with its
//!    reversibility tier. Autonomous execution is only ever allowed for safe and
//!    reversible actions, under a daily cap, and only when the operator turned it
//!    on. Everything else becomes a pending card that waits.
//!
//! The user's decisions — accept, reject, ignore, snooze — are recorded
//! ([`feedback`]) and fold back into the policy gate, so the agent that pings too
//! often gets quieter and the agent whose suggestions get accepted is trusted with
//! more. That loop is the whole difference between a proactive agent and a nag.
//!
//! The durable types — the card, the watch rule, the tables they live in — are owned
//! by [`phoenix_storage_surrealdb::proactive`](phoenix_storage_surrealdb::proactive); this crate owns the
//! behavior. The design borrows from Anthropic's Claude Duet (approval-first actions,
//! a scheduled brief, "message only when it matters"), the AWS signal-activated agent
//! pattern (hot-path filtering, digest aggregation, reversibility tiering, structural
//! capability binding), and THUNLP's ProactiveAgent (accept / reject / ignore as the
//! training signal for when to intervene). It is written down in
//! `docs/PROACTIVE_AGENT.md`.

pub mod brief;
pub mod changefeed;
pub mod engine;
pub mod envelope;
pub mod feedback;
pub mod inbox;
pub mod item;
pub mod judgment;
pub mod mandate;
pub mod plugin;
pub mod policy;
pub mod router;
pub mod signal;
pub mod watch;

pub use brief::{Brief, BriefKind, BriefInputs};
pub use changefeed::ChangefeedConsumer;
pub use engine::{EngineStatus, ProactiveEngine, TickSummary};
pub use envelope::{EventActor, PhoenixEventEnvelope};
pub use feedback::{FeedbackDecision, SensitivityModel};
pub use inbox::{SuggestionCard, SuggestionInbox, SuggestionStatus};
pub use item::{
    ItemStatus, Proposal, ProposalKind, Proposals, ProactiveItem, ReversibilityTier,
};
pub use judgment::{Judgment, Judge, ModelCall, Verdict};
pub use mandate::{AutonomyLevel, OperatorMandate};
pub use phoenix_storage_surrealdb::proactive::{KindDecisionCounts, RunOutcome, WaitingApproval};
pub use plugin::ProactivePlugin;
pub use policy::{DeferralReason, DropReason, GateOutcome, GatePolicy};
pub use signal::{Severity, Signal, SignalKind};
pub use watch::{WatchMetric, WatchOp, WatchRule};
