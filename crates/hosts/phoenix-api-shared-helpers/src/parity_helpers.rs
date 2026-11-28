//! Compatibility facade for the parity helper surface.
//!
//! The canonical implementation lives in
//! `phoenix_api_kernel::parity_helpers`. This module is intentionally a pure
//! `pub use` so every historical path —
//! `phoenix_api_shared_helpers::parity_helpers::*`,
//! `routes::parity::*`, `phoenix_api_kernel::parity_helpers::*` — resolves to
//! one and the same function. The dependency direction must be
//! shared-helpers -> kernel: reversing it would be a Cargo cycle because the
//! shared helpers crate also owns `require_workflows_read`, `resolve_owner`
//! and the other route-support functions built on kernel `AppState`.

pub use phoenix_api_kernel::parity_helpers::*;
