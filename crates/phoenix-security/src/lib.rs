//! Security primitives: secrets, redaction, path jails, SSRF guards and permission policy.
//!
//! All crates that perform I/O should import `phoenix_security` and route their untrusted
//! inputs through the appropriate guard before a network request or filesystem write.

pub mod path;
pub mod policy;
pub mod redact;
pub mod secret;
pub mod ssrf;

pub use path::{JailError, PathJail};
pub use policy::{PermissionPolicy, PolicyAction, Rule};
pub use redact::{Redactor, REDACTED};
pub use secret::{auth_store_path, Secret, SecretError};
pub use ssrf::{EgressError, EgressPolicy};
