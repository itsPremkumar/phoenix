#![forbid(unsafe_code)]
//! Shared core repositories extracted from phoenix-storage-surrealdb.
//! Other repository crates depend on this for SurrealCoreStore and record types.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_contracts::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub mod core;
    pub mod references;
    pub mod unification;
    pub mod task_dispatch;
    pub mod swarm_repository;
}

pub use repositories::core::*;
pub use repositories::references::*;
pub use repositories::unification::*;
pub use repositories::task_dispatch::*;
pub use repositories::swarm_repository::*;
