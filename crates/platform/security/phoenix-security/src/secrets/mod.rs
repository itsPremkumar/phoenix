#![allow(unused_variables, dead_code)]

pub mod apply;
pub mod plan;

pub use apply::{ApplyOutcome, ApplyReport, SecretPlanError};
pub use plan::{Plan, PlanError, PlanTarget, RefSource, SecretRef, TargetType};

pub const MAX_PLAN_BYTES: usize = 16 * 1024 * 1024;

pub const MAX_PLAN_TARGETS: usize = 256;

pub const FORBIDDEN_PATH_SEGMENTS: &[&str] = &["__proto__", "prototype", "constructor"];

pub fn is_forbidden_segment(segment: &str) -> bool {
    FORBIDDEN_PATH_SEGMENTS.contains(&segment)
}
