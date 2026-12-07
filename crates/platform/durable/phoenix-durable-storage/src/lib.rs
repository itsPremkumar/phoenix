#![forbid(unsafe_code)]

pub mod backend;
pub mod conformance;

pub use backend::{SurrealEndpoint, SurrealStorage};
