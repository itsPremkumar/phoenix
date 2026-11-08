//! The structural memory types (plan `docs/MEMORY_TYPES_IMPLEMENTATION_PLAN.md`
//! W1.1 / W2.1 / W3.2 / W3.6): thin, testable surfaces over the same substrate
//! contract the lifecycle jobs use.
//!
//! * [`blackboard::Blackboard`] — W3.6, the multi-agent coordination store:
//!   sections, keys, payloads, tombstone-safe clearing. LIVE SELECT push lives
//!   in the superagent realtime layer; this is the store+read surface.
//! * [`prospective::ProspectiveMemory`] — W2.1, intentions with their trigger
//!   condition stored in the record (`cron` | `event_match` | `threshold`),
//!   surfaced by the trigger, never by similarity.
//! * [`temporal::TemporalGraph`] — W3.2, bi-temporal facts: assert with
//!   `asserted_at`/`valid_from`, retract with `valid_until`, query as-of any
//!   instant, with supersession chains when a fact changes.
//! * [`working::WorkingMemory`] — W1.1, rolling per-thread context snapshots
//!   with supersession and expiry-aware reads.
//!
//! Every structure owns nothing durable: it composes [`crate::lifecycle_jobs`]
//! substrate calls, so the substrate remains the only owner of memory rows.

pub mod blackboard;
pub mod prospective;
pub mod temporal;
pub mod working;

pub use blackboard::Blackboard;
pub use prospective::{ProspectiveMemory, TriggerWhen};
pub use temporal::TemporalGraph;
pub use working::WorkingMemory;
