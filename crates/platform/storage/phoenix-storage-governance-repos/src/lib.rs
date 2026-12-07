#![forbid(unsafe_code)]
//! Repository implementations moved from phoenix-storage-surrealdb.
//! The parent re-exports these modules so all historical paths keep working.

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub mod approval_repository;
    pub mod capability_ledger;
    pub mod estop_repository;
    pub mod identity;
    pub mod scope;
}
