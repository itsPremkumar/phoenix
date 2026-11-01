//! Security primitives: secrets, redaction, path jails, SSRF guards and permission policy.
//!
//! All crates that perform I/O should import `phoenix_security` and route their untrusted
//! inputs through the appropriate guard before a network request or filesystem write.

pub mod capture;
pub mod consequence;
pub mod fs_ops;
pub mod path;
pub mod policy;
pub mod redact;
pub mod scan;
pub mod secret;
pub mod ssrf;
pub mod taint;
pub mod plugin;
pub mod router;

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
