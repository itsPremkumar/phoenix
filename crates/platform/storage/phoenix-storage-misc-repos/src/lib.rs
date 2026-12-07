#![forbid(unsafe_code)]
//! Miscellaneous repositories moved from phoenix-storage-surrealdb.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub use phoenix_storage_core_repos::repositories::task_dispatch;
    pub use phoenix_storage_core_repos::repositories::core;
    pub use phoenix_storage_core_repos::repositories::references;
    pub mod board_repository;
    pub mod job_repository;
    pub mod usage_repository;
    pub mod audit_repository;
    pub mod run_recovery;
    pub mod session_snapshot;
    pub mod provider_diagnostics;
    pub mod autopilot_repository;
    pub mod operations_repository;
    pub mod effects_repository;
    pub mod file_intents;
    pub mod notification_repository;
    pub mod tool_ledger;
    pub mod repair_repository;
    pub mod capability_repository;
    pub mod artifacts;
    pub mod goal_repository;
    pub mod managed_subagent_repository;
    pub mod bot_config_repository;
    pub mod expert_repository;
    pub mod routing_repository;
    pub mod runtime_config_repository;
}


