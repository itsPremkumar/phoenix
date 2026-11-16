#![allow(unused_imports, unused_mut, dead_code)]

pub mod routes;

use phoenix_durable_core::Harness;
use std::sync::Arc;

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
