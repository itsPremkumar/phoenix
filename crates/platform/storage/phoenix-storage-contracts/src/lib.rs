#![forbid(unsafe_code)]
//! Contract traits, record re-exports and support helpers extracted from
//! `phoenix-storage-surrealdb`. Everything the moved modules reference as
//! `crate::X` is re-exported here so no source edits to those files were needed.

pub use phoenix_storage_records::records;
pub use phoenix_storage_schema::execution_schema;
pub use phoenix_surreal_engine::*;

pub mod contracts;
pub mod support;
pub use contracts::*;

pub mod memory_substrate;

pub mod repositories {
    pub mod common;
}
