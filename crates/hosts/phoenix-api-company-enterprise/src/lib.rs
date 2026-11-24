//! Route modules moved from phoenix-api; parent re-exports preserve paths.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_api_kernel::*;
pub use phoenix_api_shared_helpers::parity_helpers::*;
pub use phoenix_api_shared_helpers::require_workflows_read;

pub mod routes {
    pub use phoenix_api_kernel::parity_helpers as parity;
    pub use phoenix_api_kernel::{iso_now, require_ledger, api_error_json};
    pub use phoenix_api_shared_helpers::require_workflows_read;
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
    }
}

pub mod enterprise_pipeline;
pub mod enterprise_releases;
pub mod war_rooms;
