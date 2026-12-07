#![forbid(unsafe_code)]
//! Integration route modules moved from phoenix-api.
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_api_kernel::*;
pub use phoenix_api_shared_helpers::parity_helpers::*;
pub use phoenix_api_shared_helpers::{approval_json, parse_goal_task_ids, require_workflows_read, resolve_owner};

pub mod routes {
    pub use phoenix_api_shared_helpers::parity_helpers as parity;
    pub use phoenix_api_kernel::{iso_now, require_ledger, api_error_json, auth, http_security, Extras, kv_read, kv_write};
    pub use crate::command_handlers;
    pub use phoenix_api_collaboration::collaboration;
    pub use phoenix_api_cognitive::cognitive::plan_mode;
    pub use phoenix_api_shared_helpers::{approval_json, parse_goal_task_ids, require_workflows_read, resolve_owner};
    pub mod browser {
        pub use phoenix_api_kernel::require_permission;
        pub use crate::browser::origin_allowed;
    }
}

pub mod a2a;
pub mod automations;
pub mod browser;
pub mod browser_stream;
pub mod captures;

pub mod command_handlers;
pub mod command_handlers_fleet;
pub mod commands;
pub mod cron;
pub mod mcp_tasks;

pub mod phoenix_link;
pub mod tool_permissions;
pub mod webhooks;
