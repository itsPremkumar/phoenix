#![forbid(unsafe_code)]
//! Provider implementations extracted from phoenix-models.
//! Parent re-exports under the historical `providers` path.

#[path = "providers/declarative_loader.rs"]
pub mod declarative_loader;
pub mod providers;
