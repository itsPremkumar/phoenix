//! HTTP API for Messages plugin.

pub mod handlers;
pub mod router;

pub use router::create_messages_router;
