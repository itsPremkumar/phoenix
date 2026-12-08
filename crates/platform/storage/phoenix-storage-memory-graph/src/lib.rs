#![forbid(unsafe_code)]
//! Repository implementations moved from phoenix-storage-surrealdb.
//! The parent re-exports these modules so all historical paths keep working.

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub mod graph_repository;
    pub mod group_graph_repository;
}

