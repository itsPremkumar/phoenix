//! Remaining parity route modules moved from phoenix-api.
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_api_kernel::*;
pub use phoenix_api_shared_helpers::parity_helpers::*;
pub use phoenix_api_parity_ext::goals_ext;

pub mod routes {
    pub use phoenix_api_shared_helpers::parity_helpers as parity;
    pub use phoenix_api_kernel::{iso_now, require_ledger, api_error_json};
    pub use phoenix_api_cognitive::cognitive::agent_memory;
    pub use phoenix_api_integrations::command_handlers;
    pub use phoenix_api_execution::execution::{operations, projects};
    pub use phoenix_api_core::core::policy;
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
    }
}

pub mod agents_ext;
pub mod channels_ext;
pub mod company_ops;
pub mod free_router;
pub mod harness;
pub mod intelligence;
pub mod office;
pub mod ops_tail;
pub mod projects;
pub mod scheduled;
pub mod surfaces;
