//! Plugin system: a `PluginManifest` describes a plugin, a `PluginRegistry`
//! resolves plugins by *capability*, and `loader`/`macros` make registration
//! near-zero-boilerplate.
//!
//! Every backend, memory type, retrieval mode, and lifecycle process is a
//! `MemoryPlugin`. Only SurrealDB implements `PluginBackend` in this project,
//! but the registry is open.

mod capabilities;
mod loader;
mod macros;
mod manifest;
mod registry;

pub use capabilities::*;
pub use loader::*;
pub use manifest::*;
pub use registry::*;
