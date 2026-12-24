#![forbid(unsafe_code)]
//! Execution route family extracted from `phoenix-api`.
//! The parent crate re-exports it under the historical `routes::execution` path.

pub mod execution;
mod parity_compat;
