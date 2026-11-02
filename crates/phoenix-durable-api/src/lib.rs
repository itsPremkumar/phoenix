//! HTTP/SSE surface for Phoenix Durable, mounted under `/api/durable/*`.
#![allow(unused_imports, unused_mut, dead_code)]
//!
//! The router state is just `Arc<Harness>`; routes are registered into the
//! existing `phoenix-api` transport via its `Extras` seam, matching the
//! existing auth/token model.

pub mod routes;

use std::sync::Arc;
use phoenix_durable_core::Harness;

/// Shared state for the durable API routes.
#[derive(Clone)]
pub struct DurableState {
    pub harness: Arc<Harness>,
}

impl DurableState {
    pub fn new(harness: Arc<Harness>) -> Self {
        Self { harness }
    }
}

pub fn router(state: DurableState) -> axum::Router {
    routes::router(state)
}
