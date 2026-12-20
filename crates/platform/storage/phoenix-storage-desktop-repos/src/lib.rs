#![forbid(unsafe_code)]
//! Desktop embodiment repositories backed by the external `SurrealDB` store.

pub use phoenix_storage_contracts::*;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::common;
    pub mod desktop_repository;
}
