#![forbid(unsafe_code)]
//! Repository implementations moved from phoenix-storage-surrealdb.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;

pub mod delegation_repository;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub use phoenix_storage_core_repos::repositories::task_dispatch;
    pub mod bot_repository;
    pub mod peer_repository;
}
