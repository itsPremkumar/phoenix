//! Storage module for Messages plugin.

pub mod repository;
pub mod surrealdb;

pub use repository::MessagesPluginRepository;
pub use surrealdb::SurrealMessagesStore;
