#![forbid(unsafe_code)]
//! Company workforce routes moved from phoenix-api.

pub use phoenix_api_kernel::*;
pub use phoenix_api_shared_helpers::parity_helpers::*;
pub use phoenix_api_company_core::companies;
pub use phoenix_api_integrations::command_handlers;
pub use phoenix_api_parity_rest::channels_ext;

pub mod routes {
    pub mod parity {
        pub use phoenix_api_shared_helpers::parity_helpers::*;
        pub use phoenix_api_parity_rest::channels_ext;
    }
    pub use phoenix_api_kernel::iso_now;
    pub use phoenix_api_integrations::command_handlers;
    pub use phoenix_api_collaboration::collaboration;
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
    }
}

pub mod workforce;
pub mod bot_settings;
pub mod bot_roster;
pub mod workforce_restart_recovery;
pub mod company_workforce;
