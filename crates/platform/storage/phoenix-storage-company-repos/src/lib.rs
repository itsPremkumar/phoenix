#![forbid(unsafe_code)]
//! Repository implementations moved from phoenix-storage-surrealdb.
//! The parent re-exports these modules so all historical paths keep working.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;
pub use phoenix_storage_live::changefeed;

pub mod company_project_recall;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub mod company_os;
    pub mod mcp_task_repository;
    pub mod mod_repository;
    pub mod war_room_repository;
    pub mod conversation;
    pub mod agent_message_repository;
    pub mod assistant_repository;
}



