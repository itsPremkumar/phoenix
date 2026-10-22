//! The event subsystem.
//!
//! Three things live here, and they are three because they answer three different
//! questions:
//!
//! * [`log`] — *what happened, and in what order?* A durable sequence with a
//!   monotonic cursor, where a gap is reported rather than skipped.
//! * [`streams`] — *who may see it, right now?* Access, admission, lag and redaction
//!   for a live consumer.
//! * [`audit`] — *what was decided, and where?* A security decision that names the
//!   boundary it was made at.
//!
//! The common property is that **every default is the restrictive one**. A consumer
//! that has lost its place is told to rebase rather than silently given a shorter
//! answer. A consumer that may not see an event is not told the event exists. A
//! security decision names where it happened, because "denied" without a boundary
//! cannot be acted on.

pub mod audit;
pub mod coalesce;
pub mod log;
pub mod streams;

pub use audit::{SecurityAuditEvent, SecurityAuditTrail, SecurityBoundary, SecurityDecision};
pub use coalesce::{CoalescingSink, Edge, RecordingSink};
pub use log::{
    redact, DurableEventLog, EventCursor, EventLogError, EventSink, FailureCategory, ReplayGap,
    RuntimeEvent, RuntimeEventKind,
};
pub use streams::{
    access, redact_for_stream, AccessDecision, AdmissionDecision, EventOutcome, EventStream,
    StreamConsumer,
};
