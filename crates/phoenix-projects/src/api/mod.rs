//! HTTP API for Projects plugin.

pub mod handlers;
pub mod router;

pub use router::create_projects_router;
