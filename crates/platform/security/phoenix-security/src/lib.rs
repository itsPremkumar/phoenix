pub mod capture;
pub mod credential_pool;
pub mod credentials;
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
pub mod secret_source;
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
pub use secret::{
    auth_store_path, classify_reference, constant_time_eq, expand_env_placeholders,
    resolve_reference, Secret, SecretError, SecretReference,
};
pub use ssrf::{EgressError, EgressPolicy};
pub use taint::{screen, TaintFinding, TaintReport};
