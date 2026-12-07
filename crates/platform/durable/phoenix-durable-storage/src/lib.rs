#![forbid(unsafe_code)]
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub mod backend;
pub mod conformance;

pub use backend::{SurrealEndpoint, SurrealStorage};
