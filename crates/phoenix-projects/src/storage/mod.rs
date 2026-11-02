//! Storage module for Projects plugin.

pub mod repository;
pub mod surrealdb;

pub use repository::ProjectPluginRepository;
pub use surrealdb::SurrealProjectStore;
