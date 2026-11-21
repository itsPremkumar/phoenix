//! Alpha-parity compatibility HTTP surface for Phoenix.
//!
//! Extracted from phoenix-api to compile as a separate crate. Every route is
//! verbatim from the original `routes/parity` module — same paths, same
//! payloads, same response contract. The handlers access the shared state
//! through `phoenix_api::AppState`, which phoenix-api re-exports from its
//! kernel.

pub mod routes;

pub use routes::router;
