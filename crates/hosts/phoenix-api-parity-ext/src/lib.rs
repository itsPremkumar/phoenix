#![forbid(unsafe_code)]
//! Route modules moved from phoenix-api; parent re-exports preserve paths.

pub use phoenix_api_kernel::*;
pub use phoenix_api_shared_helpers::parity_helpers::*;
pub use phoenix_api_shared_helpers::require_workflows_read;

pub mod routes {
    pub use phoenix_api_kernel::parity_helpers as parity;
    pub use phoenix_api_kernel::{api_error_json, iso_now, require_ledger};
    pub use phoenix_api_shared_helpers::require_workflows_read;
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
    }
}

pub mod apex_tail;
pub mod arena_ext;
pub mod autonomy;
pub mod evolution_ext;
pub mod gateway_aliases;
pub mod goals_ext;
pub mod integrations;
pub mod mcp_ext;
pub mod missions_ext;
pub mod mods_ext;
pub mod workflows_ext;
