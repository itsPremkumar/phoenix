//! Shared route helpers extracted from phoenix-api so route crates can depend
//! on them without a cycle.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_api_kernel::*;

pub mod parity_helpers;

/// Shared read-only permission check used by enterprise/parity route modules.
pub fn require_workflows_read(
    state: &AppState,
    principal: &Principal,
) -> Result<(), axum::response::Response> {
    require_permission(
        state,
        principal,
        phoenix_security::identity::Resource::Workflows,
        phoenix_security::identity::Action::Read,
    )
}

