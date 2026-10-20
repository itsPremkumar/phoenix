//! Phoenix automations: the persisted scheduler.
//!
//! An *automation* is a schedule, a payload and the state of its last run. The subsystem is
//! the Rust counterpart of OpenClaw 2.0's "Automations" surface: a job persists in SQLite,
//! the scheduler wakes it at the right moment, and every run is recorded.
//!
//! # What is here
//!
//! * [`cron`] — a self-contained cron parser with Vixie `OR` day semantics and croner-style
//!   `+` `AND` semantics.
//! * [`schedule`] — the three time-based schedule kinds: `at`, `every` and `cron`.
//! * [`job`] — the job, payload, session target, delivery mode and runtime state.
//! * [`service`] — the decision layer: arming, claiming, running, backoff and auto-disable.
//!
//! # What is deliberately not here
//!
//! The OpenClaw 2.0 reference also has `on-exit` and `stream` schedules and a `script`
//! payload. All three need a supervised, long-lived process tree or a JavaScript code-mode
//! executor that outlives a single turn. Phoenix's execution model is spawn-and-kill per
//! turn, so porting them would mean a different runtime, not a feature. They are recorded as
//! omissions in `docs/OPENCLAW_2_FEATURE_ANALYSIS.md`.
//!
//! # Safety properties
//!
//! * A job's tool allowlist can only narrow. The service never widens it.
//! * A job that fails ten times in a row is auto-disabled with the reason persisted, so a
//!   broken schedule cannot spin forever.
//! * A one-shot job removes itself only after a *successful* run; a failed one survives for
//!   inspection.
//! * A disabled job is never claimed.
//! * A webhook delivery must be an `https://` URL.

pub mod cron;
pub mod job;
pub mod schedule;
pub mod service;

pub use cron::{CronError, CronExpr};
pub use job::{
    AutomationJob, AutomationRun, AutomationState, AutoDisableReason, DeliveryMode, Payload,
    RunStatus, SessionTarget,
};
pub use schedule::{Schedule, ScheduleError};
pub use service::{
    AutomationError, AutomationExecutor, AutomationService, CreateAutomation, ExecutionOutcome,
    MAX_CONSECUTIVE_RUN_FAILURES, MAX_CONSECUTIVE_SCHEDULE_ERRORS,
};
