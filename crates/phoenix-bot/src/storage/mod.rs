//! Storage interfaces and SurrealDB persistence adapters for Bot Mode.

pub mod repository;
pub mod surrealdb;

pub use repository::*;
pub use surrealdb::*;
