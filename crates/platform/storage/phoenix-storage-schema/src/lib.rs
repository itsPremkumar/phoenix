#![forbid(unsafe_code)]
//! Schema constants extracted from `phoenix-storage-surrealdb`.
//! The parent crate re-exports these modules under their historical paths.

pub mod execution_schema;
pub mod schema;

/// Versioned migration loader. `schema/mod.rs` declares the module under
/// `schema::migrations` for historical reasons; re-export it here so callers
/// can use the shorter `phoenix_storage_schema::migrations` path without
/// compiling the loader twice.
pub use schema::migrations;
