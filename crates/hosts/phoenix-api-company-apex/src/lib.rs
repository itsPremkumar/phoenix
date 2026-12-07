#![forbid(unsafe_code)]
//! Company apex routes moved from phoenix-api.

pub use phoenix_api_kernel::*;
pub use phoenix_api_shared_helpers::parity_helpers::*;

pub mod routes {
    pub use phoenix_api_shared_helpers::parity_helpers as parity;
    pub use phoenix_api_core::core::policy;
    pub use phoenix_api_shared_helpers::require_workflows_read;
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
    }
}

pub mod apex;
