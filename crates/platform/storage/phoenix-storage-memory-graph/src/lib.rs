#![forbid(unsafe_code)]
//! Repository implementations moved from phoenix-storage-surrealdb.
//! The parent re-exports these modules so all historical paths keep working.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub mod graph_repository;
    pub mod group_graph_repository;
}

