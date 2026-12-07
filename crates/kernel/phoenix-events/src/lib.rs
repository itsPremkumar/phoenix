#![forbid(unsafe_code)]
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
