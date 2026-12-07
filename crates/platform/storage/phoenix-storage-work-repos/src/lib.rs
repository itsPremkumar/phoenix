#![forbid(unsafe_code)]
//! Repository implementations moved from phoenix-storage-surrealdb.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub use phoenix_storage_core_repos::repositories::task_dispatch;
    pub mod task_repository;
    pub mod scheduled_repository;
    pub mod workflow_repository;
    pub mod automation;
    pub mod project_repository;
    pub mod cron_repository;
    pub mod batch_repository;
    pub mod worktree;
    pub mod run_repository;
    pub mod skill_repository;
    pub mod goal_contract_repository;
}
