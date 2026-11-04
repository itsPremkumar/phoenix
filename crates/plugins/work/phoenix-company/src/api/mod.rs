//! HTTP API for Company OS plugin.

pub mod handlers;
pub mod router;

pub use router::create_company_router;
