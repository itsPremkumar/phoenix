//! Declarative credential plans.
#![allow(unused_variables, dead_code)]
//!
//! Phoenix resolves credentials through references — `env:NAME`, `file:/path` and
//! `phoenix-auth:PROVIDER` — but it had no way to *migrate* a credential that is still lying
//! in plaintext in a `.env` file or a configuration file.
//!
//! This is the port of OpenClaw 2.0's `secrets apply` plan. A plan is a file that declares
//! where a credential should end up and where it comes from:
//!
//! ```json
//! {
//!   "version": 1,
//!   "protocolVersion": 1,
//!   "targets": [
//!     {
//!       "type": "auth-store.apiKey",
//!       "path": "providers.openai",
//!       "pathSegments": ["providers", "openai"],
//!       "providerId": "openai",
//!       "ref": { "source": "env", "id": "OPENAI_API_KEY" }
//!     }
//!   ]
//! }
//! ```
//!
//! The contract is strict, because a credential migration is a write to the machine's
//! secrets:
//!
//! * **Nothing is written before everything validates.** A plan with one bad target writes
//!   nothing at all.
//! * **A dry run changes nothing.** It reports exactly what would change.
//! * **A failed write rolls back.** The targets are snapshotted before the first write, and
//!   a later failure restores them.
//! * **The source can be scrubbed.** After a migration the plaintext is removed from the
//!   file it came from, so the credential exists in one place.
//!
//! Executable secret providers are deliberately *not* supported: a plan that could run a
//! command would be a plan that could run anything.

pub mod apply;
pub mod plan;

pub use apply::{ApplyOutcome, ApplyReport, SecretPlanError};
pub use plan::{Plan, PlanError, PlanTarget, RefSource, SecretRef, TargetType};

/// The largest a plan file may be, in bytes.
pub const MAX_PLAN_BYTES: usize = 16 * 1024 * 1024;

/// The largest number of targets one plan may hold.
pub const MAX_PLAN_TARGETS: usize = 256;

/// The path segments that are never allowed in a target path.
///
/// They are the prototype-pollution names. A plan is data, and a path is data too, but a
/// path that can reach an object's prototype is not something to write.
pub const FORBIDDEN_PATH_SEGMENTS: &[&str] = &["__proto__", "prototype", "constructor"];

/// Is this path segment forbidden?
pub fn is_forbidden_segment(segment: &str) -> bool {
    FORBIDDEN_PATH_SEGMENTS.contains(&segment)
}
