//! Security primitives: secrets, redaction, path jails, SSRF guards and permission policy.
//!
//! All crates that perform I/O should import `phoenix_security` and route their untrusted
//! inputs through the appropriate guard before a network request or filesystem write.
//!
//! The former `phoenix-trust`, `phoenix-secrets`, `phoenix-keyring-store`,
//! `phoenix-identity`, `phoenix-execpolicy`, `phoenix-process-hardening` and
//! `phoenix-bwrap` crates now live here as [`trust`], [`secrets`],
//! [`keyring_store`], [`identity`], [`execpolicy`], [`process_hardening`] and
//! the `bwrap` binary (see `docs/CRATE_CONSOLIDATION_PLAN.md`, Tier 3 #15);
//! the old crate names remain as compatibility shims.

pub mod capture;
pub mod consequence;
pub mod execpolicy;
pub mod fs_ops;
pub mod identity;
pub mod keyring_store;
pub mod path;
pub mod plugin;
pub mod policy;
pub mod process_hardening;
pub mod redact;
pub mod router;
pub mod scan;
pub mod secret;
pub mod secrets;
pub mod ssrf;
pub mod taint;
pub mod trust;

pub use plugin::SecurityPlugin;

pub use capture::{is_sensitive_header, redact_headers, redact_json, redact_url};
pub use consequence::{analyze, Consequence};
pub use fs_ops::{CopyLimits, CopyReport};
pub use path::{JailError, PathJail};
pub use policy::{PermissionPolicy, PolicyAction, Rule};
pub use redact::{Redactor, REDACTED};
pub use scan::{scan_json, scan_text, ScanReport, SecretFinding};
pub use secret::{auth_store_path, Secret, SecretError};
pub use ssrf::{EgressError, EgressPolicy};
pub use taint::{screen, TaintFinding, TaintReport};
