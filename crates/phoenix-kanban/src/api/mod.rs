//! HTTP API for Kanban plugin.

pub mod handlers;
pub mod router;

pub use router::create_kanban_router;
