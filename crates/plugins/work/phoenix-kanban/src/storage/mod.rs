//! Storage module for Kanban plugin.

pub mod repository;
pub mod surrealdb;

pub use repository::KanbanRepository;
pub use surrealdb::SurrealKanbanStore;
