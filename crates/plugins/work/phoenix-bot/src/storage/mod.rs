//! Storage interfaces and SurrealDB persistence adapters for Bot Mode.

pub mod directory;
pub mod repository;
pub mod surrealdb;

pub use directory::*;
pub use repository::*;
pub use surrealdb::*;
