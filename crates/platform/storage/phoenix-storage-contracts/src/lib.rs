#![forbid(unsafe_code)]
//! Contract traits, record re-exports and support helpers extracted from
//! `phoenix-storage-surrealdb`. Everything the moved modules reference as
//! `crate::X` is re-exported here so no source edits to those files were needed.

#![allow(unused_imports)]

pub use phoenix_surreal_engine::*;
pub use phoenix_storage_records::records;
pub use phoenix_storage_schema::execution_schema;

pub mod support;
pub mod contracts;
pub use contracts::*;

pub mod memory_substrate;

pub mod repositories {
    pub mod common;
}
