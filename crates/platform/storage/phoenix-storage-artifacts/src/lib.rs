#![forbid(unsafe_code)]
//! Artifact verification and git-shadow checkpoint primitives.
//!
//! These modules were extracted from `phoenix-storage-surrealdb` so the large
//! storage crate can be compiled in smaller pieces. The original crate
//! re-exports them under their historical paths, so no consumer changes.

pub mod artifact;
pub mod checkpoint;
